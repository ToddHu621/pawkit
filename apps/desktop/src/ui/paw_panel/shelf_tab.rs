//! 置物架的文件卡片、投递区与快捷整理操作（卡片右上角一键移除 + 自然可读文件名 + 行内清空/撤销）。

use super::tab_helpers::{
    fit_single_line_galley, island_pill_btn_role, mix_tint, paint_dashed_rounded_rect,
};
use super::*;
use crate::assist::{drag_files_out, shelf_metadata::{self, ShelfFileInfo}};
use crate::config::DesktopSkinPreset;
use crate::ui::island_paint::{self, effective_page_preset, page_domain_colors};
use crate::ui::theme::{tfont, tfont_w, Surface, TypeRole};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

pub(super) const SHELF_EMPTY_HEIGHT: f32 = 168.0;
pub(super) const SHELF_GALLERY_HEIGHT: f32 = 168.0;
const VISIBLE_CARDS: usize = 5;

#[derive(Clone, Copy)]
pub(super) struct ShelfPageTheme {
    pub(super) primary: Color32,
    secondary: Color32,
    card: Color32,
    selected: Color32,
    accent: Color32,
    danger: Color32,
    add_fill: Color32,
    add_ink: Color32,
}

pub(super) fn shelf_page_theme(
    preset: DesktopSkinPreset,
    skin: &DesktopSkinPalette,
) -> ShelfPageTheme {
    use DesktopSkinPreset::*;
    let danger = if skin.is_dark {
        Color32::from_rgb(0xF8, 0x71, 0x71)
    } else {
        Color32::from_rgb(0xDC, 0x26, 0x26)
    };
    let (card, primary, secondary, selected, accent, add_ink) =
        match (preset, effective_page_preset(preset, skin)) {
            (FluidCloud, FluidCloud) => {
                (0x1D2830, 0xF2F8F7, 0xC3D1D3, 0x264740, 0x95E4D0, 0x102B27)
            }
            (ClassicBlack, ClassicBlack) => {
                (0x191B1A, 0xF3F5F0, 0xADB5AB, 0x272F1C, 0xD5EB92, 0x242D10)
            }
            (WarmPorcelain, WarmPorcelain) => {
                (0xF7E9D6, 0x362B25, 0x705F50, 0xF3DFCD, 0x895035, 0xFFFCF6)
            }
            (MistMica, MistMica) => (0xF3F5F8, 0x202832, 0x5C6573, 0xE9EFFF, 0x3457AE, 0xFFFFFF),
            _ => {
                let domain = page_domain_colors(PawTab::Shelf, skin);
                return ShelfPageTheme {
                    primary: skin.text_primary,
                    secondary: skin.text_muted,
                    card: domain.card_bg,
                    selected: skin.hover_fill,
                    accent: domain.accent,
                    danger,
                    add_fill: domain.chip_bg,
                    add_ink: skin.text_primary,
                };
            }
        };
    let rgb = |value: u32| Color32::from_rgb((value >> 16) as u8, (value >> 8) as u8, value as u8);
    let mut card_col = rgb(card);
    if preset == FluidCloud {
        let [r, g, b, _] = card_col.to_array();
        card_col = Color32::from_rgba_unmultiplied(r, g, b, 118);
    }
    ShelfPageTheme {
        primary: rgb(primary),
        secondary: rgb(secondary),
        card: card_col,
        selected: rgb(selected),
        accent: rgb(accent),
        danger,
        add_fill: rgb(accent),
        add_ink: rgb(add_ink),
    }
}

#[derive(Default)]
pub(super) struct ShelfTab {
    cleared: Vec<PathBuf>,
    hovered_full_name: Option<String>,
    confirm_clear: bool,
    selected: BTreeSet<PathBuf>,
    last_selected: Option<PathBuf>,
}

impl ShelfTab {
    pub(super) fn close_menu(&mut self) {
        self.confirm_clear = false;
        self.selected.clear();
        self.last_selected = None;
    }

    pub(super) fn has_undo(&self) -> bool {
        !self.cleared.is_empty()
    }

    fn clear(&mut self, files: &mut Vec<PathBuf>) {
        self.cleared = std::mem::take(files);
        self.confirm_clear = false;
        self.selected.clear();
        self.last_selected = None;
    }

    fn undo_clear(&mut self, files: &mut Vec<PathBuf>) {
        let mut restored = std::mem::take(&mut self.cleared);
        for path in files.drain(..) {
            if !restored.contains(&path) {
                restored.push(path);
            }
        }
        *files = restored;
    }
}

/// 置物架扩展名色标方案（文件画廊高辨识度色卡）。
fn shelf_badge_color(ext_tag: &str, unavailable: bool) -> Color32 {
    if unavailable {
        return Color32::from_rgb(0xEF, 0x44, 0x44);
    }
    match ext_tag {
        "PDF" => Color32::from_rgb(0xEF, 0x44, 0x44),
        "DOC" | "DOCX" | "TXT" | "MD" | "RTF" => Color32::from_rgb(0x3B, 0x82, 0xF6),
        "XLS" | "XLSX" | "CSV" => Color32::from_rgb(0x22, 0xC5, 0x5E),
        "PPT" | "PPTX" | "KEY" => Color32::from_rgb(0xF9, 0x73, 0x16),
        "ZIP" | "7Z" | "RAR" | "TAR" | "GZ" => Color32::from_rgb(0xF5, 0x9E, 0x0B),
        "PNG" | "JPG" | "JPEG" | "SVG" | "WEBP" | "GIF" | "BMP" | "ICO" => {
            Color32::from_rgb(0xA8, 0x55, 0xF7)
        }
        "MP3" | "FLAC" | "WAV" | "OGG" | "M4A" | "MP4" | "MOV" | "MKV" | "WEBM" => {
            Color32::from_rgb(0x06, 0xB6, 0xD4)
        }
        "RS" | "PY" | "JS" | "TS" | "GO" | "C" | "CPP" | "JSON" | "TOML" | "YAML" => {
            Color32::from_rgb(0x10, 0xB9, 0x81)
        }
        "目录" => Color32::from_rgb(0xFB, 0xBF, 0x24),
        _ => Color32::from_rgb(0x64, 0x74, 0x8B),
    }
}

/// 绘制 `30×35 * s` 折角文档卡片 / 暖黄立体文件夹矢量图标。
fn paint_shelf_doc_card(
    painter: &egui::Painter,
    center: Pos2,
    s: f32,
    ext_tag: &str,
    is_dir: bool,
    unavailable: bool,
    skin: &DesktopSkinPalette,
) {
    if is_dir && !unavailable {
        let w = 31.0 * s;
        let h = 24.0 * s;
        let body = Rect::from_center_size(center + Vec2::new(0.0, 2.2 * s), Vec2::new(w, h));
        let tab = Rect::from_min_size(
            Pos2::new(body.left() + 1.5 * s, body.top() - 4.0 * s),
            Vec2::new(12.5 * s, 6.2 * s),
        );
        let back_col = Color32::from_rgb(0xD9, 0x77, 0x06);
        let front_col = Color32::from_rgb(0xFB, 0xBF, 0x24);
        painter.rect_filled(tab, 2.5 * s, back_col);
        painter.rect_filled(body, 4.0 * s, back_col);
        let pocket = Rect::from_min_max(Pos2::new(body.left(), body.top() + 4.3 * s), body.max);
        painter.rect_filled(pocket, 4.0 * s, front_col);
        return;
    }

    let w = 29.0 * s;
    let h = 34.5 * s;
    let rect = Rect::from_center_size(center, Vec2::new(w, h));
    let fold = 7.6 * s;
    let paper = if unavailable {
        if skin.is_dark {
            Color32::from_rgb(56, 48, 52)
        } else {
            Color32::from_rgb(244, 234, 236)
        }
    } else if skin.is_dark {
        Color32::from_rgb(232, 236, 244)
    } else {
        Color32::from_rgb(246, 248, 252)
    };
    let fold_shade = if unavailable {
        Color32::from_rgb(120, 82, 88)
    } else {
        Color32::from_rgb(186, 196, 214)
    };

    let r = 3.4 * s;
    let poly = vec![
        Pos2::new(rect.left() + r, rect.top()),
        Pos2::new(rect.right() - fold, rect.top()),
        Pos2::new(rect.right(), rect.top() + fold),
        Pos2::new(rect.right(), rect.bottom() - r),
        Pos2::new(rect.right() - r, rect.bottom()),
        Pos2::new(rect.left() + r, rect.bottom()),
        Pos2::new(rect.left(), rect.bottom() - r),
        Pos2::new(rect.left(), rect.top() + r),
    ];
    painter.add(egui::Shape::convex_polygon(poly, paper, Stroke::NONE));
    painter.add(egui::Shape::convex_polygon(
        vec![
            Pos2::new(rect.right() - fold, rect.top()),
            Pos2::new(rect.right(), rect.top() + fold),
            Pos2::new(rect.right() - fold, rect.top() + fold),
        ],
        fold_shade,
        Stroke::NONE,
    ));

    let line_col = if unavailable {
        Color32::from_rgb(140, 108, 114)
    } else {
        Color32::from_rgb(196, 204, 218)
    };
    for (dy, lw) in [(10.0_f32, 12.5_f32), (13.8, 17.0)] {
        painter.rect_filled(
            Rect::from_min_size(
                Pos2::new(rect.left() + 4.3 * s, rect.top() + dy * s),
                Vec2::new(lw * s, (1.4 * s).max(1.0)),
            ),
            0.7 * s,
            line_col,
        );
    }

    let badge_col = shelf_badge_color(ext_tag, unavailable);
    let badge_lbl = if unavailable { "已移位" } else { ext_tag };
    let badge_h = 12.2 * s;
    let badge_rect = Rect::from_center_size(
        Pos2::new(center.x, rect.bottom() - 8.2 * s),
        Vec2::new(w - 2.4 * s, badge_h),
    );
    painter.rect_filled(badge_rect, 2.8 * s, badge_col);
    let mut badge_font = if badge_lbl.is_ascii() {
        tfont_w(Surface::Panel, TypeRole::Axis, Weight::Medium, s)
    } else {
        tfont(Surface::Panel, TypeRole::Caption, s)
    };
    let max_badge_w = (badge_rect.width() - 2.0 * s).max(12.0 * s);
    let raw_w = painter
        .layout_no_wrap(badge_lbl.to_owned(), badge_font.clone(), Color32::WHITE)
        .size()
        .x;
    if raw_w > max_badge_w {
        badge_font.size *= (max_badge_w / raw_w).max(0.72);
    }
    let g = fit_single_line_galley(painter, badge_lbl, badge_font, Color32::WHITE, max_badge_w);
    paint_crisp_galley(
        &painter.with_clip_rect(badge_rect),
        badge_rect.center() - g.mesh_bounds.center().to_vec2(),
        g,
        Color32::WHITE,
    );
}

/// 绘制卡片右上角小圆形 `×` 移除图标（仅在卡片悬停或按钮聚焦时显示）。
fn paint_card_remove_badge(
    painter: &egui::Painter,
    center: Pos2,
    radius: f32,
    hovered: bool,
    theme: ShelfPageTheme,
    skin: &DesktopSkinPalette,
    s: f32,
) {
    let bg = if hovered {
        theme.danger
    } else if skin.is_dark {
        Color32::from_rgba_unmultiplied(46, 38, 44, 218)
    } else {
        Color32::from_rgba_unmultiplied(110, 118, 130, 195)
    };
    let fg = Color32::WHITE;
    painter.circle_filled(center, radius, bg);
    let d = radius * 0.36;
    let st = Stroke::new((1.25 * s).max(1.0), fg);
    painter.line_segment(
        [center + Vec2::new(-d, -d), center + Vec2::new(d, d)],
        st,
    );
    painter.line_segment(
        [center + Vec2::new(-d, d), center + Vec2::new(d, -d)],
        st,
    );
}

#[allow(clippy::too_many_arguments)]
fn shelf_inline_text_btn(
    ui: &mut egui::Ui,
    id_salt: &str,
    label: &str,
    weight: Weight,
    normal_ink: Color32,
    hover_ink: Color32,
    hover_bg: Color32,
    s: f32,
) -> egui::Response {
    let measure = ui.painter().layout_no_wrap(
        label.into(),
        tfont_w(Surface::Panel, TypeRole::Caption, weight, s),
        normal_ink,
    );
    let size = Vec2::new(measure.size().x + 10.0 * s, 18.0 * s);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label));
    let hovered = resp.hovered() || resp.has_focus();
    let ink = if hovered { hover_ink } else { normal_ink };
    if hovered {
        ui.painter().rect_filled(rect, 5.0 * s, hover_bg);
    }
    let g = ui.painter().layout_no_wrap(
        label.into(),
        tfont_w(Surface::Panel, TypeRole::Caption, weight, s),
        ink,
    );
    paint_crisp_galley(
        ui.painter(),
        rect.center() - g.mesh_bounds.center().to_vec2(),
        g,
        ink,
    );
    let _ = id_salt;
    resp
}

impl PawPanelState {
    pub(super) fn render_tab_shelf(
        &mut self,
        ui: &mut egui::Ui,
        body: &mut PawPanelBodyData<'_>,
        close_now: &mut bool,
        out: &mut PawFrameOutput,
    ) {
        let s = active_drawer_scale(ui.ctx());
        let skin = active_desktop_skin(ui.ctx());
        let theme = shelf_page_theme(body.settings.desktop_skin, &skin);
        let drag_over = ui.input(|i| !i.raw.hovered_files.is_empty());
        let has_undo = self.shelf_tab.has_undo();
        let total = body.daily.shelf_files.len();
        let infos = shelf_metadata::snapshot(ui.ctx(), &body.daily.shelf_files);
        let has_unavailable = body
            .daily
            .shelf_files
            .iter()
            .any(|path| infos.get(path) == Some(&ShelfFileInfo::Unavailable));
        ui.spacing_mut().item_spacing.y = 3.0 * s;

        if total == 0 {
            self.shelf_tab.confirm_clear = false;
        }

        if total > 0 || has_undo {
            let preview_name = (!has_undo)
                .then(|| self.shelf_tab.hovered_full_name.clone())
                .flatten();
            let hint = if has_undo && total == 0 {
                format!("已清空 {} 项（原文件未删除）", self.shelf_tab.cleared.len())
            } else if let Some(ref full) = preview_name {
                full.clone()
            } else if total > VISIBLE_CARDS {
                format!("{total} 项 · 滚轮左右查看")
            } else {
                format!("{total} 项 · 单击打开，拖出使用")
            };
            let hint_color = if preview_name.is_some() {
                theme.primary
            } else {
                theme.secondary
            };
            let mut undo = false;
            let mut clear_now = false;
            let mut pick_files = false;
            let mut prune_now = false;
            split_row(
                ui,
                19.0 * s,
                |ui| {
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(&hint)
                                .font(tfont(Surface::Panel, TypeRole::Footnote, s))
                                .color(hint_color),
                        )
                        .truncate(),
                    );
                },
                |ui| {
                    if has_undo && total == 0 {
                        undo = island_pill_btn_role(
                            ui,
                            "undo_shelf_clear",
                            "撤销",
                            TypeRole::Caption,
                            Weight::Medium,
                            17.5 * s,
                            8.0 * s,
                            theme.add_fill,
                            mix_tint(theme.add_fill, theme.add_ink, 0.08),
                            theme.add_ink,
                            s,
                        )
                        .clicked();
                    } else if total > 0 {
                        if self.shelf_tab.confirm_clear {
                            if shelf_inline_text_btn(
                                ui,
                                "shelf_clear_cancel",
                                "取消",
                                Weight::Regular,
                                theme.secondary,
                                theme.primary,
                                theme.primary.gamma_multiply(0.10),
                                s,
                            )
                            .clicked()
                            {
                                self.shelf_tab.confirm_clear = false;
                                ui.ctx().request_repaint();
                            }
                            if shelf_inline_text_btn(
                                ui,
                                "shelf_clear_confirm",
                                "确认清空",
                                Weight::Semibold,
                                theme.danger,
                                theme.danger,
                                theme.danger.gamma_multiply(0.16),
                                s,
                            )
                            .clicked()
                            {
                                clear_now = true;
                            }
                        } else {
                            let sel_count = self.shelf_tab.selected.len();
                            if sel_count > 0
                                && shelf_inline_text_btn(
                                    ui,
                                    "shelf_remove_selected",
                                    &format!("移出({sel_count})"),
                                    Weight::Regular,
                                    theme.danger,
                                    theme.danger,
                                    theme.danger.gamma_multiply(0.14),
                                    s,
                                )
                                .clicked()
                            {
                                let sel = std::mem::take(&mut self.shelf_tab.selected);
                                self.shelf_tab.last_selected = None;
                                body.daily.shelf_files.retain(|p| !sel.contains(p));
                                self.measured_tab_panel_h = None;
                                body.daily.save();
                                ui.ctx().request_repaint();
                            }
                            if shelf_inline_text_btn(
                                ui,
                                "shelf_clear_all",
                                "清空",
                                Weight::Regular,
                                theme.secondary,
                                theme.danger,
                                theme.danger.gamma_multiply(0.13),
                                s,
                            )
                            .clicked()
                            {
                                self.shelf_tab.confirm_clear = true;
                                ui.ctx().request_repaint();
                            }
                            if shelf_inline_text_btn(
                                ui,
                                "shelf_share_files",
                                "分享",
                                Weight::Regular,
                                theme.secondary,
                                theme.accent,
                                theme.accent.gamma_multiply(0.14),
                                s,
                            )
                            .clicked()
                            {
                                let share_targets: Vec<PathBuf> = if self.shelf_tab.selected.is_empty()
                                {
                                    body.daily.shelf_files.clone()
                                } else {
                                    body.daily
                                        .shelf_files
                                        .iter()
                                        .filter(|p| self.shelf_tab.selected.contains(*p))
                                        .cloned()
                                        .collect()
                                };
                                let ok = crate::shell::native_stage::share_sheet::show_windows_share_sheet(
                                    share_targets,
                                    "小兜置物架文件".into(),
                                );
                                if !ok {
                                    out.commands.push(StageCommand::NotifyCopied(
                                        "当前没有可分享的常规文件（已跳过文件夹与快捷方式）",
                                    ));
                                } else {
                                    *close_now = true;
                                }
                            }
                            if shelf_inline_text_btn(
                                ui,
                                "shelf_add_files",
                                "添加",
                                Weight::Regular,
                                theme.secondary,
                                theme.accent,
                                theme.accent.gamma_multiply(0.14),
                                s,
                            )
                            .clicked()
                            {
                                pick_files = true;
                            }
                            if has_unavailable
                                && shelf_inline_text_btn(
                                    ui,
                                    "shelf_prune",
                                    "清理失效",
                                    Weight::Regular,
                                    theme.secondary,
                                    theme.primary,
                                    theme.primary.gamma_multiply(0.10),
                                    s,
                                )
                                .clicked()
                            {
                                prune_now = true;
                            }
                        }
                    }
                },
            );
            if undo {
                self.shelf_tab.undo_clear(&mut body.daily.shelf_files);
                self.measured_tab_panel_h = None;
                body.daily.save();
                ui.ctx().request_repaint();
            } else if clear_now {
                self.shelf_tab.clear(&mut body.daily.shelf_files);
                self.measured_tab_panel_h = None;
                body.daily.save();
                out.animating = true;
                ui.ctx().request_repaint();
            } else if pick_files {
                out.commands.push(StageCommand::PickShelfFiles);
            } else if prune_now {
                body.daily
                    .shelf_files
                    .retain(|path| infos.get(path) != Some(&ShelfFileInfo::Unavailable));
                self.measured_tab_panel_h = None;
                body.daily.save();
                out.animating = true;
                ui.ctx().request_repaint();
            }
        } else {
            self.shelf_tab.hovered_full_name = None;
        }

        let width = ui.available_width();
        let height = 89.0 * s;
        if drag_over {
            self.shelf_tab.hovered_full_name = None;
            let (target, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
            paint_shelf_drop_target(ui, target, theme, s);
            return;
        }
        if body.daily.shelf_files.is_empty() {
            self.shelf_tab.hovered_full_name = None;
            render_empty_shelf(ui, width, theme, s, out);
            return;
        }

        self.shelf_tab
            .selected
            .retain(|p| body.daily.shelf_files.contains(p));
        let gap = 5.0 * s;
        let tile_width = (width - (VISIBLE_CARDS - 1) as f32 * gap) / VISIBLE_CARDS as f32;
        let mut next_hovered_full_name: Option<String> = None;
        let mut remove_path: Option<PathBuf> = None;
        let mut toggle_select_path: Option<(PathBuf, bool)> = None;
        let mut drag_request: Option<(PathBuf, bool)> = None;
        let selected_snapshot = self.shelf_tab.selected.clone();
        let swap_drag = body.settings.shelf_swap_drag_buttons;
        let mut render_cards = |ui: &mut egui::Ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for path in &body.daily.shelf_files {
                    let (card, _) =
                        ui.allocate_exact_size(Vec2::new(tile_width, height), Sense::hover());
                    if !ui.is_rect_visible(card) {
                        continue;
                    }
                    let info = infos.get(path).copied();
                    let is_selected = selected_snapshot.contains(path);
                    let action =
                        paint_shelf_card_selectable(ui, card, path, info, is_selected, theme, &skin, s);
                    if let Some(full) = action.hovered_full_name {
                        next_hovered_full_name = Some(full);
                    }
                    let available = info.is_some_and(|info| info != ShelfFileInfo::Unavailable);
                    if action.remove_clicked {
                        remove_path = Some(path.clone());
                    } else if available && (action.drag_started || action.right_drag_started) {
                        let is_move = if action.right_drag_started {
                            !swap_drag
                        } else {
                            swap_drag
                        };
                        drag_request = Some((path.clone(), is_move));
                    } else if action.select_ctrl || action.select_shift {
                        toggle_select_path = Some((path.clone(), action.select_shift));
                    } else if info != Some(ShelfFileInfo::Unavailable) && action.open_clicked {
                        open_file_or_reveal(path, false);
                        *close_now = true;
                    } else if action.reveal_clicked {
                        open_file_or_reveal(path, true);
                        *close_now = true;
                    }
                }
            });
        };
        ui.allocate_ui_with_layout(
            Vec2::new(width, height),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                if body.daily.shelf_files.len() <= VISIBLE_CARDS {
                    render_cards(ui);
                    return;
                }
                let offset_id = ui.id().with("shelf_scroll_pos");
                let max_offset = ((body.daily.shelf_files.len() - VISIBLE_CARDS) as f32
                    * (tile_width + gap))
                    .max(0.0);
                let scroll = if ui.rect_contains_pointer(ui.max_rect()) {
                    super::mark_panel_wheel_owned(ui.ctx());
                    ui.input(|input| input.raw_scroll_delta.y)
                } else {
                    0.0
                };
                let offset = ui
                    .ctx()
                    .data(|data| data.get_temp::<f32>(offset_id))
                    .unwrap_or(0.0);
                let scroll_area = egui::ScrollArea::horizontal()
                    .id_salt("shelf_gallery")
                    .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                    .drag_to_scroll(false)
                    .horizontal_scroll_offset((offset - scroll * 1.25).clamp(0.0, max_offset))
                    .show(ui, render_cards);
                ui.ctx()
                    .data_mut(|data| data.insert_temp(offset_id, scroll_area.state.offset.x));
                if scroll != 0.0 {
                    ui.ctx().input_mut(|input| {
                        input.raw_scroll_delta.y = 0.0;
                        input.smooth_scroll_delta.y = 0.0;
                    });
                }
            },
        );
        if let Some((path, is_shift)) = toggle_select_path {
            if is_shift {
                if let Some(anchor) = self.shelf_tab.last_selected.as_ref() {
                    if let (Some(a), Some(b)) = (
                        body.daily.shelf_files.iter().position(|p| p == anchor),
                        body.daily.shelf_files.iter().position(|p| p == &path),
                    ) {
                        let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
                        for p in &body.daily.shelf_files[lo..=hi] {
                            self.shelf_tab.selected.insert(p.clone());
                        }
                    } else {
                        self.shelf_tab.selected.insert(path.clone());
                    }
                } else {
                    self.shelf_tab.selected.insert(path.clone());
                }
            } else if !self.shelf_tab.selected.remove(&path) {
                self.shelf_tab.selected.insert(path.clone());
            }
            self.shelf_tab.last_selected = Some(path);
            ui.ctx().request_repaint();
        }
        if let Some((drag_path, is_move)) = drag_request {
            let batch: Vec<PathBuf> = if self.shelf_tab.selected.contains(&drag_path)
                && self.shelf_tab.selected.len() > 1
            {
                body.daily
                    .shelf_files
                    .iter()
                    .filter(|p| self.shelf_tab.selected.contains(*p))
                    .cloned()
                    .collect()
            } else {
                vec![drag_path]
            };
            drag_files_out(&batch, is_move);
            ui.ctx()
                .input_mut(|input| input.pointer = Default::default());
        }
        if let Some(target) = remove_path {
            body.daily.shelf_files.retain(|file| *file != target);
            self.shelf_tab.selected.remove(&target);
            self.shelf_tab.cleared.clear();
            self.measured_tab_panel_h = None;
            body.daily.save();
            out.animating = true;
            ui.ctx().request_repaint();
        }
        if self.shelf_tab.hovered_full_name != next_hovered_full_name {
            self.shelf_tab.hovered_full_name = next_hovered_full_name;
            ui.ctx().request_repaint();
        }
    }
}

fn render_empty_shelf(
    ui: &mut egui::Ui,
    width: f32,
    theme: ShelfPageTheme,
    s: f32,
    out: &mut PawFrameOutput,
) {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 108.0 * s), Sense::click());
    let response = response.on_hover_cursor(CursorIcon::PointingHand);
    response.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::WidgetType::Button,
            true,
            "把文件拖到这儿，只记位置，不复制文件 · 点一下选择文件",
        )
    });
    if response.hovered() || response.has_focus() {
        ui.painter()
            .rect_filled(rect, 12.0 * s, theme.card.gamma_multiply(0.6));
    }
    paint_dashed_rounded_rect(
        ui.painter(),
        rect.shrink(s),
        11.0 * s,
        1.2 * s,
        theme.secondary,
        4.8 * s,
        3.6 * s,
        0.0,
    );
    island_paint::paint_tray_icon(
        ui.painter(),
        Pos2::new(rect.center().x, rect.top() + 27.0 * s),
        29.0 * s,
        0.0,
        theme.secondary,
        theme.card,
    );
    for (label, y, font, ink) in [
        (
            "把文件拖到这儿",
            60.0,
            tfont(Surface::Panel, TypeRole::Headline, s),
            theme.primary,
        ),
        (
            "只记位置，不复制文件 · 点一下选择文件",
            77.0,
            tfont(Surface::Panel, TypeRole::Footnote, s),
            theme.secondary,
        ),
    ] {
        let g = fit_single_line_galley(ui.painter(), label, font, ink, width - 12.0 * s);
        let center = Pos2::new(rect.center().x, rect.top() + y * s);
        paint_crisp_galley(
            ui.painter(),
            center - g.mesh_bounds.center().to_vec2(),
            g,
            ink,
        );
    }
    if response.clicked() {
        out.commands.push(StageCommand::PickShelfFiles);
    }
}

fn paint_shelf_drop_target(ui: &egui::Ui, rect: Rect, theme: ShelfPageTheme, s: f32) {
    ui.painter().rect_filled(rect, 9.5 * s, theme.selected);
    paint_dashed_rounded_rect(
        ui.painter(),
        rect.shrink(s),
        8.5 * s,
        1.3 * s,
        theme.accent,
        4.8 * s,
        3.6 * s,
        0.0,
    );
    island_paint::paint_tray_icon(
        ui.painter(),
        rect.center() - Vec2::new(0.0, 11.0 * s),
        24.0 * s,
        0.0,
        theme.accent,
        theme.card,
    );
    let g = ui.painter().layout_no_wrap(
        "松开以添加".into(),
        tfont(Surface::Panel, TypeRole::Headline, s),
        theme.primary,
    );
    let center = rect.center() + Vec2::new(0.0, 16.0 * s);
    paint_crisp_galley(
        ui.painter(),
        center - g.mesh_bounds.center().to_vec2(),
        g,
        theme.primary,
    );
}

struct ShelfCardOutcome {
    open_clicked: bool,
    reveal_clicked: bool,
    drag_started: bool,
    right_drag_started: bool,
    select_ctrl: bool,
    select_shift: bool,
    remove_clicked: bool,
    hovered_full_name: Option<String>,
}

#[cfg_attr(not(test), allow(dead_code))]
#[allow(clippy::too_many_arguments)]
fn paint_shelf_card(
    ui: &egui::Ui,
    card: Rect,
    path: &Path,
    info: Option<ShelfFileInfo>,
    theme: ShelfPageTheme,
    skin: &DesktopSkinPalette,
    s: f32,
) -> ShelfCardOutcome {
    paint_shelf_card_selectable(ui, card, path, info, false, theme, skin, s)
}

#[allow(clippy::too_many_arguments)]
fn paint_shelf_card_selectable(
    ui: &egui::Ui,
    card: Rect,
    path: &Path,
    info: Option<ShelfFileInfo>,
    selected: bool,
    theme: ShelfPageTheme,
    skin: &DesktopSkinPalette,
    s: f32,
) -> ShelfCardOutcome {
    let is_dir = info == Some(ShelfFileInfo::Directory);
    let unavailable = info == Some(ShelfFileInfo::Unavailable);
    let full_name = path
        .file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy();
    let stem = if is_dir { None } else { path.file_stem() };
    let display_name = stem.map_or_else(|| full_name.clone(), |name| name.to_string_lossy());
    let extension = path
        .extension()
        .filter(|ext| !ext.is_empty())
        .map(|ext| ext.to_string_lossy().to_ascii_uppercase());
    let icon_ext = if is_dir {
        "目录"
    } else {
        extension
            .as_deref()
            .filter(|ext| ext.len() <= 4)
            .unwrap_or("文件")
    };

    // 先注册整卡交互，再注册右上角 × 移除按钮（后注册者命中优先级更高，确保点 × 不会误打开文件）
    let card_resp = ui
        .interact(
            card,
            ui.id().with(("shelf_card", path)),
            Sense::click_and_drag(),
        )
        .on_hover_cursor(CursorIcon::PointingHand);
    card_resp.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, true, full_name.as_ref())
    });

    let remove_center = card.right_top() + Vec2::new(-10.0 * s, 10.0 * s);
    let remove_rect = Rect::from_center_size(remove_center, Vec2::splat(16.0 * s));
    let remove_resp = ui
        .interact(
            remove_rect,
            ui.id().with(("shelf_card_remove", path)),
            Sense::click(),
        )
        .on_hover_cursor(CursorIcon::PointingHand);
    remove_resp.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "从置物架移除")
    });

    let card_hovered = ui.rect_contains_pointer(card) || card_resp.has_focus();
    let remove_hovered = remove_resp.hovered() || remove_resp.has_focus();
    let show_remove = card_hovered || remove_hovered;
    let painter = ui.painter().with_clip_rect(card.intersect(ui.clip_rect()));
    if selected {
        painter.rect_filled(card, 9.5 * s, theme.selected.gamma_multiply(0.55));
        painter.rect_stroke(
            card,
            9.5 * s,
            Stroke::new((1.25 * s).max(1.0), theme.accent),
            StrokeKind::Inside,
        );
    } else if card_hovered {
        let hover_bg = if skin.is_dark {
            Color32::from_rgba_unmultiplied(255, 255, 255, 22)
        } else {
            Color32::from_rgba_unmultiplied(24, 34, 48, 16)
        };
        painter.rect_filled(card, 9.5 * s, hover_bg);
    }

    let lift = if card_hovered && !remove_resp.hovered() {
        -1.6 * s
    } else {
        0.0
    };
    paint_shelf_doc_card(
        &painter,
        Pos2::new(card.center().x, card.top() + 29.0 * s + lift),
        s,
        icon_ext,
        is_dir,
        unavailable,
        skin,
    );

    // 清晰易读的克制字号 + 自然尾部省略（不把中文名截断成「其…发票」）
    let text_w = (card.width() - 8.0 * s).max(1.0);
    let name_font = tfont_w(Surface::Panel, TypeRole::Footnote, Weight::Medium, s);
    let title = fit_single_line_galley(&painter, &display_name, name_font, theme.primary, text_w);
    let name_center = Pos2::new(card.center().x, card.top() + 61.5 * s);
    paint_crisp_galley(
        &painter,
        name_center - title.mesh_bounds.center().to_vec2(),
        title,
        theme.primary,
    );

    let meta = match info {
        Some(ShelfFileInfo::File(bytes)) => {
            let ext = extension.as_deref().unwrap_or("文件");
            format!("{ext} · {}", format_file_size_short(bytes))
        }
        Some(ShelfFileInfo::Directory) => "文件夹".into(),
        Some(ShelfFileInfo::Other) => "特殊文件".into(),
        Some(ShelfFileInfo::Unavailable) => "已移位".into(),
        None => "读取中".into(),
    };
    let mut meta_font = if matches!(info, Some(ShelfFileInfo::File(_)))
        && extension.as_deref().is_some_and(str::is_ascii)
    {
        tfont(Surface::Panel, TypeRole::Axis, s)
    } else {
        tfont_w(Surface::Panel, TypeRole::Caption, Weight::Regular, s)
    };
    let meta_width = painter
        .layout_no_wrap(meta.clone(), meta_font.clone(), theme.secondary)
        .size()
        .x;
    if meta_width > text_w {
        meta_font.size *= ((text_w - 2.5 * s) / meta_width).max(0.76);
    }
    let details = fit_single_line_galley(&painter, &meta, meta_font, theme.secondary, text_w);
    let detail_center = Pos2::new(card.center().x, card.top() + 76.5 * s);
    paint_crisp_galley(
        &painter,
        detail_center - details.mesh_bounds.center().to_vec2(),
        details,
        theme.secondary,
    );

    if show_remove {
        paint_card_remove_badge(
            &painter,
            remove_center,
            6.5 * s,
            remove_hovered,
            theme,
            skin,
            s,
        );
    }

    let remove_clicked = show_remove && remove_resp.clicked();
    let pointer_on_remove = remove_resp.hovered() || remove_clicked;
    let mods = ui.input(|i| i.modifiers);
    let primary_click = !pointer_on_remove && card_resp.clicked();
    let select_ctrl = primary_click && (mods.ctrl || mods.command);
    let select_shift = primary_click && mods.shift;
    let open_clicked = !pointer_on_remove
        && !select_ctrl
        && !select_shift
        && (card_resp.clicked()
            || (card_resp.has_focus() && ui.input(|input| input.key_pressed(Key::Enter))));
    let drag_started =
        !pointer_on_remove && card_resp.drag_started_by(egui::PointerButton::Primary);
    let right_drag_started =
        !pointer_on_remove && card_resp.drag_started_by(egui::PointerButton::Secondary);
    let reveal_clicked = !pointer_on_remove && card_resp.secondary_clicked();

    // 悬停任意卡片时，在顶部状态行清晰预览完整文件名（包含扩展名）
    let hovered_full_name = (card_hovered && !ui.input(|input| input.pointer.any_down()))
        .then(|| full_name.into_owned());

    ShelfCardOutcome {
        open_clicked,
        reveal_clicked,
        drag_started,
        right_drag_started,
        select_ctrl,
        select_shift,
        remove_clicked,
        hovered_full_name,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shelf_undo_restores_original_order_and_keeps_new_files_without_duplicates() {
        let mut shelf = ShelfTab::default();
        let folder = PathBuf::from("项目素材");
        let pdf = PathBuf::from("报价单.pdf");
        let txt = PathBuf::from("待办清单.txt");
        let mut files = vec![pdf.clone(), folder.clone()];
        shelf.clear(&mut files);
        assert!(files.is_empty());
        assert!(shelf.has_undo());

        shelf.close_menu();
        files.extend([txt.clone(), folder.clone()]);
        shelf.undo_clear(&mut files);
        assert_eq!(files, [pdf, folder, txt]);
        assert!(!shelf.has_undo());
    }

    #[test]
    fn shelf_card_shows_readable_tail_ellipsis_and_top_right_remove_button() {
        let ctx = egui::Context::default();
        crate::ui::theme::install_fonts_and_theme(&ctx);
        set_active_drawer_scale(&ctx, 1.0);
        let preset = DesktopSkinPreset::FluidCloud;
        let skin = DesktopSkinPalette::resolve(preset, 950, false);
        let theme = shelf_page_theme(preset, &skin);
        assert_eq!(theme.add_fill, Color32::from_rgb(0x95, 0xE4, 0xD0));

        let card_rect = std::cell::Cell::new(Rect::NOTHING);
        let mut removed = false;
        let out = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let (card, _) = ui.allocate_exact_size(Vec2::new(65.0, 91.0), Sense::hover());
                card_rect.set(card);
                let outcome = paint_shelf_card(
                    ui,
                    card,
                    Path::new("其他费用发票清单.pdf"),
                    Some(ShelfFileInfo::File(80 * 1024)),
                    theme,
                    &skin,
                    1.0,
                );
                removed = outcome.remove_clicked;
            });
        });
        let card = card_rect.get();
        let rm_pos = card.right_top() + Vec2::new(-10.0, 10.0);
        let has_card_box = |shapes: &[egui::epaint::ClippedShape]| {
            shapes.iter().any(|shape| match &shape.shape {
                egui::Shape::Rect(rect_shape) => rect_shape.rect == card,
                _ => false,
            })
        };
        let has_remove_badge = |shapes: &[egui::epaint::ClippedShape]| {
            let has_circle = shapes.iter().any(|shape| match &shape.shape {
                egui::Shape::Circle(circle) => circle.center.distance(rm_pos) < 1.0,
                _ => false,
            });
            let cross_lines = shapes
                .iter()
                .filter(|shape| match &shape.shape {
                    egui::Shape::LineSegment { points, .. } => {
                        points[0].distance(rm_pos) < 8.0 && points[1].distance(rm_pos) < 8.0
                    }
                    _ => false,
                })
                .count();
            has_circle && cross_lines == 2
        };

        assert!(!removed);
        assert!(
            !has_card_box(&out.shapes),
            "未悬停卡片不应绘制背景框或边框"
        );
        assert!(
            !has_remove_badge(&out.shapes),
            "未悬停卡片不应渲染右上角 × 移除徽标"
        );
        assert!(
            !out.shapes
                .iter()
                .any(|shape| matches!(&shape.shape, egui::Shape::Circle(_))),
            "未悬停卡片不应出现圆形移除底板"
        );
        let title = out
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                egui::Shape::Text(text) if text.galley.text().starts_with("其他费用") => {
                    Some(text.galley.text().to_owned())
                }
                _ => None,
            })
            .expect("文件名应自然从开头显示且可读");
        assert!(title.starts_with("其他费用"), "不应中间截断成难以辨认前缀: {title}");
        let details = out
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                egui::Shape::Text(text) if text.galley.text() == "PDF · 80 KB" => {
                    Some((text, shape.clip_rect))
                }
                _ => None,
            })
            .expect("文件类型与大小应同一行绘制");
        assert!(!details.0.galley.elided);
        assert!(details.1.contains_rect(details.0.visual_bounding_rect()));

        // 悬停卡片时显示柔和圆角高亮（无边框）以及右上角 × 移除徽标
        let hovered_out = ctx.run(
            egui::RawInput {
                events: vec![egui::Event::PointerMoved(card.center())],
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let (card, _) = ui.allocate_exact_size(Vec2::new(65.0, 91.0), Sense::hover());
                    let _ = paint_shelf_card(
                        ui,
                        card,
                        Path::new("其他费用发票清单.pdf"),
                        Some(ShelfFileInfo::File(80 * 1024)),
                        theme,
                        &skin,
                        1.0,
                    );
                });
            },
        );
        let hover_backdrop = hovered_out
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                egui::Shape::Rect(rect_shape) if rect_shape.rect == card => Some(rect_shape),
                _ => None,
            })
            .expect("悬停卡片时应绘制柔和圆角高亮");
        assert_eq!(hover_backdrop.stroke, Stroke::NONE);
        assert_eq!(
            hover_backdrop.fill,
            Color32::from_rgba_unmultiplied(255, 255, 255, 22)
        );
        assert!(
            has_remove_badge(&hovered_out.shapes),
            "悬停卡片时应显示右上角 × 移除徽标"
        );

        // 点击右上角 × 移除按钮应触发 remove_clicked 且不触发打开
        let mut click_removed = false;
        let mut click_opened = false;
        let _ = ctx.run(
            egui::RawInput {
                events: vec![
                    egui::Event::PointerMoved(rm_pos),
                    egui::Event::PointerButton {
                        pos: rm_pos,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    },
                    egui::Event::PointerButton {
                        pos: rm_pos,
                        button: egui::PointerButton::Primary,
                        pressed: false,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let (card, _) = ui.allocate_exact_size(Vec2::new(65.0, 91.0), Sense::hover());
                    let outcome = paint_shelf_card(
                        ui,
                        card,
                        Path::new("其他费用发票清单.pdf"),
                        Some(ShelfFileInfo::File(80 * 1024)),
                        theme,
                        &skin,
                        1.0,
                    );
                    click_removed = outcome.remove_clicked;
                    click_opened = outcome.open_clicked;
                });
            },
        );
        assert!(click_removed && !click_opened, "点右上角 × 应直接移除而非打开文件");
    }

    #[test]
    fn shelf_six_files_shows_wheel_hint_and_inline_add_and_clear_actions() {
        let ctx = egui::Context::default();
        crate::ui::theme::install_fonts_and_theme(&ctx);
        let mut shelf = PawPanelState::default();
        let files = [
            "灵感笔记.md",
            "报价单.pdf",
            "项目素材",
            "待办清单.txt",
            "方案初稿.docx",
            "会议纪要.txt",
        ];
        let mut daily = DailyState {
            shelf_files: files.into_iter().map(PathBuf::from).collect(),
            ..Default::default()
        };
        let settings = Settings::default();
        let weather = WeatherPairSnapshot::default();
        let service = SafeClipboardService::start(false, || {});
        let bag = PawBagSummary {
            icon: PawBagIcon::Paw,
            has_more_dot: false,
            hover_tooltip: String::new(),
            items: Vec::new(),
        };
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(347.0, 172.0));
        let mut run_frame = |events: Vec<egui::Event>| {
            let mut frame_out = PawFrameOutput::default();
            let full = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    set_active_drawer_scale(ctx, 1.0);
                    let mut body = PawPanelBodyData {
                        now: chrono::Local::now(),
                        settings: &settings,
                        daily: &mut daily,
                        pomo: Pomodoro::Idle,
                        sedentary_secs: 0.0,
                        weather: &weather,
                        clip_svc: &service,
                        recent_otps: &[],
                        media: None,
                        lyrics: None,
                        calendar: None,
                        bag: &bag,
                        unreads_count: 0,
                    };
                    egui::CentralPanel::default()
                        .frame(egui::Frame::NONE)
                        .show(ctx, |ui| {
                            shelf.render_tab_shelf(ui, &mut body, &mut false, &mut frame_out);
                        });
                },
            );
            (full, frame_out)
        };

        let (out, _) = run_frame(Vec::new());
        assert!(
            out.shapes.iter().any(|shape| matches!(
                &shape.shape,
                egui::Shape::Text(text) if text.galley.text() == "6 项 · 滚轮左右查看"
            )),
            "6 项置物架应显示「6 项 · 滚轮左右查看」提示"
        );
        let add_rect = out
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                egui::Shape::Text(text) if text.galley.text() == "添加" => {
                    Some(text.visual_bounding_rect())
                }
                _ => None,
            })
            .expect("状态行应显示行内「添加」按钮");
        let clear_rect = out
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                egui::Shape::Text(text) if text.galley.text() == "清空" => {
                    Some(text.visual_bounding_rect())
                }
                _ => None,
            })
            .expect("状态行应显示行内「清空」按钮");
        assert!(
            add_rect.center().x < clear_rect.center().x,
            "「添加」应紧挨在「清空」左侧"
        );

        let add_pos = add_rect.center();
        let (_, click_out) = run_frame(vec![
            egui::Event::PointerMoved(add_pos),
            egui::Event::PointerButton {
                pos: add_pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
            egui::Event::PointerButton {
                pos: add_pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            },
        ]);
        assert!(
            click_out
                .commands
                .iter()
                .any(|cmd| matches!(cmd, StageCommand::PickShelfFiles)),
            "点击状态行「添加」应触发 PickShelfFiles 命令"
        );
    }

    #[test]
    fn shelf_fits_five_cards_and_replaces_them_with_one_drop_target() {
        let ctx = egui::Context::default();
        crate::ui::theme::install_fonts_and_theme(&ctx);
        let mut shelf = PawPanelState::default();
        let files = [
            "灵感笔记.md",
            "报价单.pdf",
            "项目素材",
            "待办清单.txt",
            "方案初稿.docx",
        ];
        let mut daily = DailyState {
            shelf_files: files.into_iter().map(PathBuf::from).collect(),
            ..Default::default()
        };
        let settings = Settings::default();
        let weather = WeatherPairSnapshot::default();
        let service = SafeClipboardService::start(false, || {});
        let bag = PawBagSummary {
            icon: PawBagIcon::Paw,
            has_more_dot: false,
            hover_tooltip: String::new(),
            items: Vec::new(),
        };
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(347.0, 148.0));
        let mut frame = |drag_over: bool| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    hovered_files: if drag_over {
                        vec![egui::HoveredFile {
                            path: Some(PathBuf::from("新文件.txt")),
                            ..Default::default()
                        }]
                    } else {
                        Vec::new()
                    },
                    ..Default::default()
                },
                |ctx| {
                    set_active_drawer_scale(ctx, 1.0);
                    let mut body = PawPanelBodyData {
                        now: chrono::Local::now(),
                        settings: &settings,
                        daily: &mut daily,
                        pomo: Pomodoro::Idle,
                        sedentary_secs: 0.0,
                        weather: &weather,
                        clip_svc: &service,
                        recent_otps: &[],
                        media: None,
                        lyrics: None,
                        calendar: None,
                        bag: &bag,
                        unreads_count: 0,
                    };
                    egui::CentralPanel::default()
                        .frame(egui::Frame::NONE)
                        .show(ctx, |ui| {
                            shelf.render_tab_shelf(
                                ui,
                                &mut body,
                                &mut false,
                                &mut PawFrameOutput::default(),
                            );
                        });
                },
            )
        };

        let out = frame(false);
        for name in ["灵感笔记", "报价单", "项目素材", "待办清单", "方案初稿"] {
            assert!(
                out.shapes.iter().any(|shape| matches!(
                    &shape.shape,
                    egui::Shape::Text(text)
                        if text.galley.text() == name
                            && !text.galley.elided
                            && shape.clip_rect.contains_rect(text.visual_bounding_rect())
                )),
                "{name} 应完整位于面板内"
            );
        }
        let drop = frame(true);
        assert!(drop.shapes.iter().any(|shape| matches!(
            &shape.shape,
            egui::Shape::Text(text) if text.galley.text() == "松开以添加"
        )));
        assert!(!drop.shapes.iter().any(|shape| matches!(
            &shape.shape,
            egui::Shape::Text(text) if text.galley.text() == "项目素材"
        )));
    }
}
