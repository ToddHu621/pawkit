//! 百宝袋剪贴板页。记录、收藏、复制与清空由 SafeClipboardService 管理。

use super::assistant_tabs::{fit_single_line_galley, mix_tint};
use super::*;
use crate::assist::safe_clipboard::{ClipEntry, ClipImage};
use crate::ui::i18n::{active_locale, l_loc, AppLocale};
use crate::ui::island_paint::{self, effective_page_preset, page_domain_colors};
use crate::ui::settings_view::SettingsSection;
use crate::ui::theme::{tfont, tfont_w, Surface, TypeRole};
use eframe::egui::TextureId;
use std::{collections::HashMap, sync::Arc};

pub(super) const CLIP_ROW_HEIGHT: f32 = 27.0;
pub(super) const CLIP_VISIBLE_ROWS: usize = 3;

#[derive(Clone, Copy)]
pub(super) struct ClipboardPageTheme {
    pub(super) primary: Color32,
    secondary: Color32,
    accent: Color32,
    heart_filled: Color32,
    danger: Color32,
    #[cfg_attr(not(test), allow(dead_code))]
    selected: Color32,
    #[cfg_attr(not(test), allow(dead_code))]
    paste_fill: Color32,
}

pub(super) fn clipboard_page_theme(
    preset: crate::config::DesktopSkinPreset,
    skin: &DesktopSkinPalette,
) -> ClipboardPageTheme {
    use crate::config::DesktopSkinPreset::*;
    let dom = page_domain_colors(PawTab::Clipboard, skin);
    let heart_filled = if skin.is_dark {
        Color32::from_rgb(0xF4, 0x6B, 0x82)
    } else {
        Color32::from_rgb(0xDC, 0x3E, 0x5B)
    };
    let danger = if skin.is_dark {
        Color32::from_rgb(0xF8, 0x71, 0x71)
    } else {
        Color32::from_rgb(0xDC, 0x26, 0x26)
    };
    let (primary, secondary, accent, selected, paste_fill) =
        match (preset, effective_page_preset(preset, skin)) {
            (ClassicBlack, ClassicBlack) => (0xEFF4F7, 0xA7B3BA, 0x7ED8E6, 0x11282E, 0x7ED8E6),
            (WarmPorcelain, WarmPorcelain) => (0x352D27, 0x6D6154, 0x365F78, 0xE6EBEA, 0xFFF9F0),
            (MistMica, MistMica) => (0x252834, 0x606777, 0x5753AA, 0xEFEEFA, 0xFFFFFF),
            (FluidCloud, FluidCloud) => (0xF5F7FA, 0xCFD8DE, 0xF2D39B, 0xF2D39B, 0xF2D39B),
            _ => {
                return ClipboardPageTheme {
                    primary: skin.text_primary,
                    secondary: skin.text_muted,
                    accent: dom.accent,
                    heart_filled,
                    danger,
                    selected: skin.hover_fill,
                    paste_fill: dom.accent_pill_bg,
                }
            }
        };
    let rgb = |hex: u32| Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8);
    let mut selected = rgb(selected);
    if preset == FluidCloud {
        let [r, g, b, _] = selected.to_array();
        selected = Color32::from_rgba_unmultiplied(r, g, b, 36);
    }
    ClipboardPageTheme {
        primary: rgb(primary),
        secondary: rgb(secondary),
        accent: rgb(accent),
        heart_filled,
        danger,
        selected,
        paste_fill: rgb(paste_fill),
    }
}

#[derive(Clone, Copy, Default, Hash, PartialEq, Eq)]
pub(super) enum ClipFilter {
    #[default]
    All,
    Favorites,
    Snippets,
    Links,
    Code,
    Images,
}

impl ClipFilter {
    const OPTIONS: [(Self, &'static str, &'static str); 6] = [
        (Self::All, "全部", "All"),
        (Self::Favorites, "常用", "Favs"),
        (Self::Snippets, "短语", "Snips"),
        (Self::Links, "链接", "Links"),
        (Self::Code, "代码", "Code"),
        (Self::Images, "图片", "Pics"),
    ];

    pub(super) fn matches(self, item: &ClipEntry) -> bool {
        match self {
            Self::All => true,
            Self::Favorites => item.pinned,
            Self::Snippets => false,
            Self::Links => {
                item.image.is_none()
                    && matches!(classify_clip_text(&item.text), ClipKind::Url { .. })
            }
            Self::Code => {
                item.image.is_none() && matches!(classify_clip_text(&item.text), ClipKind::Code)
            }
            Self::Images => item.image.is_some(),
        }
    }
}

#[derive(Default)]
pub(super) struct ClipboardTab {
    pub(super) filter: ClipFilter,
    snapshot: Option<(u64, Arc<[ClipEntry]>)>,
    thumbnails: HashMap<u64, Option<TextureHandle>>,
    confirm_clear: bool,
}

impl ClipboardTab {
    pub(super) fn reset_interaction(&mut self) {
        self.confirm_clear = false;
    }

    fn items(&mut self, service: &SafeClipboardService) -> Arc<[ClipEntry]> {
        let history = service.lock();
        if let Some((revision, entries)) = &self.snapshot {
            if *revision == history.version {
                return entries.clone();
            }
        }
        let entries: Arc<[ClipEntry]> = history.items.clone().into();
        self.thumbnails.retain(|id, _| {
            entries
                .iter()
                .any(|entry| entry.image.is_some_and(|img| img.id == *id))
        });
        self.snapshot = Some((history.version, entries.clone()));
        entries
    }

    fn thumbnail(
        &mut self,
        service: &SafeClipboardService,
        ctx: &egui::Context,
        image: ClipImage,
    ) -> Option<TextureId> {
        self.thumbnails
            .entry(image.id)
            .or_insert_with(|| {
                let thumb = service.thumbnail(image)?;
                Some(ctx.load_texture(
                    format!("peeko-clipboard-{:016x}", image.id),
                    ColorImage::from_rgba_unmultiplied(
                        [thumb.width() as usize, thumb.height() as usize],
                        thumb.as_raw(),
                    ),
                    TextureOptions::LINEAR,
                ))
            })
            .as_ref()
            .map(TextureHandle::id)
    }
}

#[derive(Clone, Copy)]
enum RowAction {
    Activate,
    CopyOnly,
    Favorite,
    Remove,
}

#[allow(clippy::too_many_arguments)]
fn clip_pill_btn(
    ui: &mut egui::Ui,
    label: &str,
    role: TypeRole,
    weight: Weight,
    height: f32,
    pad_x: f32,
    bg: Color32,
    hover_bg: Color32,
    fg: Color32,
    s: f32,
) -> egui::Response {
    let g = ui.painter().layout_no_wrap(
        label.to_owned(),
        tfont_w(Surface::Panel, role, weight, s),
        fg,
    );
    let w = (g.size().x + pad_x * 2.0).max(height);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, height), Sense::click());
    resp.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), label)
    });
    if ui.is_rect_visible(rect) {
        let pressed = resp.is_pointer_button_down_on();
        let draw = if pressed { rect.shrink(0.5 * s) } else { rect };
        let fill = if pressed {
            mix_tint(hover_bg, fg, 0.08)
        } else if resp.hovered() {
            hover_bg
        } else {
            bg
        };
        ui.painter().rect_filled(
            draw,
            draw.height() * 0.5,
            Color32::from_rgb(fill.r(), fill.g(), fill.b()),
        );
        paint_crisp_galley(
            ui.painter(),
            draw.center() - g.mesh_bounds.center().to_vec2(),
            g,
            fg,
        );
    }
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

impl PawPanelState {
    fn render_clipboard_filters(
        &mut self,
        ui: &mut egui::Ui,
        can_clear: bool,
        theme: ClipboardPageTheme,
        s: f32,
    ) -> bool {
        let loc = active_locale(ui.ctx());
        let width = ui.available_width();
        let (bar, _) = ui.allocate_exact_size(Vec2::new(width, 24.0 * s), Sense::hover());
        let tab_w = ((width - 78.0 * s).max(150.0 * s) / ClipFilter::OPTIONS.len() as f32)
            .min(41.0 * s);
        for (i, (filter, zh_label, en_label)) in ClipFilter::OPTIONS.into_iter().enumerate() {
            let label = l_loc(loc, zh_label, en_label);
            let selected = self.clipboard_tab.filter == filter;
            let cell = Rect::from_min_size(
                bar.min + Vec2::new(i as f32 * tab_w, 0.0),
                Vec2::new(tab_w, bar.height()),
            );
            let response = ui
                .interact(cell, ui.id().with(("clip_filter", filter)), Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand);
            response.widget_info(|| {
                egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, selected, label)
            });
            let weight = if selected {
                Weight::Medium
            } else {
                Weight::Regular
            };
            let ink = if selected || response.hovered() || response.has_focus() {
                theme.primary
            } else {
                theme.secondary
            };
            let g = ui.painter().layout_no_wrap(
                label.into(),
                tfont_w(Surface::Panel, TypeRole::Body, weight, s),
                ink,
            );
            let width = g.size().x;
            let center = cell.center() - Vec2::new(0.0, 1.0 * s);
            paint_crisp_galley(
                ui.painter(),
                center - g.mesh_bounds.center().to_vec2(),
                g,
                ink,
            );
            if selected {
                let line = Rect::from_center_size(
                    Pos2::new(cell.center().x, cell.bottom() - 1.4 * s),
                    Vec2::new(width.min(28.0 * s), 2.0 * s),
                );
                ui.painter().rect_filled(line, s, theme.accent);
            }
            if response.clicked() && !selected {
                self.clipboard_tab.filter = filter;
                self.clipboard_tab.reset_interaction();
                self.measured_tab_panel_h = None;
                ui.ctx().request_repaint();
            }
        }

        if !can_clear {
            self.clipboard_tab.confirm_clear = false;
        }
        let mut clear_now = false;
        let cy = bar.center().y - 0.8 * s;
        let right_edge = bar.right() - 4.0 * s;
        if self.clipboard_tab.confirm_clear && can_clear {
            // 原地轻量二次确认（确认删除 / 取消），避免弹出突兀白底系统菜单
            let cancel_lbl = l_loc(loc, "取消", "Cancel");
            let confirm_lbl = l_loc(loc, "确认清空", "Clear");
            let cancel_g = ui.painter().layout_no_wrap(
                cancel_lbl.into(),
                tfont_w(Surface::Panel, TypeRole::Caption, Weight::Regular, s),
                theme.secondary,
            );
            let cancel_w = cancel_g.size().x + 8.0 * s;
            let cancel_rect = Rect::from_center_size(
                Pos2::new(right_edge - cancel_w * 0.5, cy),
                Vec2::new(cancel_w, 19.0 * s),
            );
            let cancel_resp = ui
                .interact(cancel_rect, ui.id().with("clip_clear_cancel"), Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand);
            cancel_resp.widget_info(|| {
                egui::WidgetInfo::labeled(egui::WidgetType::Button, true, cancel_lbl)
            });
            let cancel_ink = if cancel_resp.hovered() || cancel_resp.has_focus() {
                theme.primary
            } else {
                theme.secondary
            };
            if cancel_resp.hovered() || cancel_resp.has_focus() {
                ui.painter().rect_filled(
                    cancel_rect,
                    5.0 * s,
                    theme.primary.gamma_multiply(0.10),
                );
            }
            let cancel_g = ui.painter().layout_no_wrap(
                cancel_lbl.into(),
                tfont_w(Surface::Panel, TypeRole::Caption, Weight::Regular, s),
                cancel_ink,
            );
            paint_crisp_galley(
                ui.painter(),
                cancel_rect.center() - cancel_g.mesh_bounds.center().to_vec2(),
                cancel_g,
                cancel_ink,
            );

            let confirm_g = ui.painter().layout_no_wrap(
                confirm_lbl.into(),
                tfont(Surface::Panel, TypeRole::Caption, s),
                theme.danger,
            );
            let confirm_w = confirm_g.size().x + 10.0 * s;
            let confirm_rect = Rect::from_center_size(
                Pos2::new(cancel_rect.left() - 3.0 * s - confirm_w * 0.5, cy),
                Vec2::new(confirm_w, 19.0 * s),
            );
            let confirm_resp = ui
                .interact(
                    confirm_rect,
                    ui.id().with("clip_clear_confirm"),
                    Sense::click(),
                )
                .on_hover_cursor(CursorIcon::PointingHand);
            confirm_resp.widget_info(|| {
                egui::WidgetInfo::labeled(egui::WidgetType::Button, true, confirm_lbl)
            });
            if confirm_resp.hovered() || confirm_resp.has_focus() {
                ui.painter().rect_filled(
                    confirm_rect,
                    5.0 * s,
                    theme.danger.gamma_multiply(0.16),
                );
            }
            paint_crisp_galley(
                ui.painter(),
                confirm_rect.center() - confirm_g.mesh_bounds.center().to_vec2(),
                confirm_g,
                theme.danger,
            );

            if confirm_resp.clicked() {
                clear_now = true;
                self.clipboard_tab.confirm_clear = false;
            } else if cancel_resp.clicked() {
                self.clipboard_tab.confirm_clear = false;
                ui.ctx().request_repaint();
            }
        } else {
            let clear_all_lbl = l_loc(loc, "删除全部", "Clear All");
            let measure = ui.painter().layout_no_wrap(
                clear_all_lbl.into(),
                tfont_w(Surface::Panel, TypeRole::Caption, Weight::Regular, s),
                theme.secondary,
            );
            let btn_w = measure.size().x + 10.0 * s;
            let btn_rect = Rect::from_center_size(
                Pos2::new(right_edge - btn_w * 0.5, cy),
                Vec2::new(btn_w, 19.0 * s),
            );
            let sense = if can_clear {
                Sense::click()
            } else {
                Sense::hover()
            };
            let resp = ui.interact(btn_rect, ui.id().with("clip_clear_all"), sense);
            resp.widget_info(|| {
                egui::WidgetInfo::labeled(egui::WidgetType::Button, can_clear, clear_all_lbl)
            });
            let hovered = can_clear && (resp.hovered() || resp.has_focus());
            let ink = if !can_clear {
                theme.secondary.gamma_multiply(0.45)
            } else if hovered {
                theme.danger
            } else {
                theme.secondary
            };
            if hovered {
                ui.painter().rect_filled(
                    btn_rect,
                    5.0 * s,
                    theme.danger.gamma_multiply(0.13),
                );
            }
            let g = ui.painter().layout_no_wrap(
                clear_all_lbl.into(),
                tfont_w(Surface::Panel, TypeRole::Caption, Weight::Regular, s),
                ink,
            );
            paint_crisp_galley(
                ui.painter(),
                btn_rect.center() - g.mesh_bounds.center().to_vec2(),
                g,
                ink,
            );
            if can_clear && resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                self.clipboard_tab.confirm_clear = true;
                ui.ctx().request_repaint();
            }
        }

        paint_clip_divider(ui.painter(), bar, theme, s);
        clear_now
    }

    pub(super) fn render_tab_clipboard(
        &mut self,
        ui: &mut egui::Ui,
        body: &PawPanelBodyData<'_>,
        close_now: &mut bool,
        out: &mut PawFrameOutput,
    ) {
        let loc = active_locale(ui.ctx());
        let s = active_drawer_scale(ui.ctx());
        let skin = active_desktop_skin(ui.ctx());
        let dom = island_paint::page_domain_colors(PawTab::Clipboard, &skin);
        let theme = clipboard_page_theme(body.settings.desktop_skin, &skin);

        if !body.settings.safe_clipboard_enabled {
            let avail_w = ui.available_width().max(160.0 * s);
            let card_h = (106.0 * s).max(84.0);
            let (card_rect, _) = ui.allocate_exact_size(Vec2::new(avail_w, card_h), Sense::hover());
            ui.add_space((3.0 * s).max(3.0));
            let inner_w = (card_rect.width() - 20.0 * s).max(80.0);

            island_paint::paint_clipboard_icon(
                ui.painter(),
                Pos2::new(card_rect.center().x, card_rect.top() + 21.0 * s),
                23.0 * s,
                skin.text_secondary,
                dom.chip_bg,
            );
            let g_head = fit_single_line_galley(
                ui.painter(),
                l_loc(loc, "随时找回复制过的内容", "Find anything you copied"),
                tfont_w(Surface::Panel, TypeRole::Headline, Weight::Bold, s),
                skin.text_primary,
                inner_w,
            );
            paint_crisp_galley(
                ui.painter(),
                Pos2::new(
                    card_rect.center().x - g_head.size().x * 0.5,
                    card_rect.top() + 41.0 * s,
                ),
                g_head,
                skin.text_primary,
            );
            let g_sub = fit_single_line_galley(
                ui.painter(),
                l_loc(
                    loc,
                    "本机留存 · 自动跳过密码管理器敏感项",
                    "Local only · Skips password managers",
                ),
                tfont(Surface::Panel, TypeRole::Footnote, s),
                skin.text_muted,
                inner_w,
            );
            paint_crisp_galley(
                ui.painter(),
                Pos2::new(
                    card_rect.center().x - g_sub.size().x * 0.5,
                    card_rect.top() + 58.0 * s,
                ),
                g_sub,
                skin.text_muted,
            );

            let btn_h = (24.5 * s).clamp(22.5, 29.0);
            let btn_row = Rect::from_min_size(
                Pos2::new(
                    card_rect.left(),
                    card_rect.bottom() - btn_h - (5.5 * s).max(4.0),
                ),
                Vec2::new(card_rect.width(), btn_h),
            );
            ui.allocate_new_ui(egui::UiBuilder::new().max_rect(btn_row), |ui| {
                ui.with_layout(egui::Layout::top_down(egui::Align::Center), |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0 * s;
                        if clip_pill_btn(
                            ui,
                            l_loc(loc, "去开启剪贴板记录", "Enable Clipboard"),
                            TypeRole::Callout,
                            Weight::Medium,
                            btn_h,
                            12.0 * s,
                            dom.chip_bg,
                            dom.chip_hover,
                            skin.text_primary,
                            s,
                        )
                        .clicked()
                        {
                            self.measured_tab_panel_h = None;
                            out.commands
                                .push(StageCommand::SetSafeClipboardEnabled(true));
                        }
                        let g_set = ui.painter().layout_no_wrap(
                            l_loc(loc, "设置", "Settings").into(),
                            tfont(Surface::Panel, TypeRole::Footnote, s),
                            skin.text_muted,
                        );
                        let (sr, s_resp) = ui.allocate_exact_size(
                            Vec2::new(g_set.size().x + 8.0 * s, btn_h),
                            Sense::click(),
                        );
                        let s_resp = s_resp.on_hover_cursor(CursorIcon::PointingHand);
                        if s_resp.hovered() {
                            ui.painter().rect_filled(sr, btn_h * 0.5, skin.hover_fill);
                        }
                        paint_crisp_galley(
                            ui.painter(),
                            sr.center() - g_set.mesh_bounds.center().to_vec2(),
                            g_set,
                            if s_resp.hovered() {
                                skin.text_primary
                            } else {
                                skin.text_muted
                            },
                        );
                        if s_resp.clicked() {
                            out.commands.push(StageCommand::OpenSettingsSection(
                                SettingsSection::Clipboard,
                            ));
                            *close_now = true;
                        }
                    });
                });
            });
            return;
        }

        let entries = self.clipboard_tab.items(body.clip_svc);
        let can_clear = entries.iter().any(|entry| !entry.pinned);
        if self.render_clipboard_filters(ui, can_clear, theme, s) {
            body.clip_svc.lock().clear_recent();
            self.measured_tab_panel_h = None;
            ui.ctx().request_repaint();
            return;
        }
        ui.add_space(2.0 * s);

        let filter = self.clipboard_tab.filter;
        if filter == ClipFilter::Snippets {
            let snippets = &body.settings.clipboard_snippets;
            if snippets.is_empty() {
                let avail_w = ui.available_width().max(140.0 * s);
                let (er, _) = ui.allocate_exact_size(Vec2::new(avail_w, 96.0 * s), Sense::hover());
                let inner_w = (er.width() - 18.0 * s).max(60.0);
                island_paint::paint_clipboard_icon(
                    ui.painter(),
                    Pos2::new(er.center().x, er.top() + 18.0 * s),
                    22.0 * s,
                    skin.text_secondary,
                    dom.chip_bg,
                );
                let g_h = fit_single_line_galley(
                    ui.painter(),
                    l_loc(loc, "还没有保存常用短语", "No saved snippets yet"),
                    tfont(Surface::Panel, TypeRole::Headline, s),
                    skin.text_primary,
                    inner_w,
                );
                paint_crisp_galley(
                    ui.painter(),
                    Pos2::new(er.center().x - g_h.size().x * 0.5, er.top() + 38.0 * s),
                    g_h,
                    skin.text_primary,
                );
                let g_s = fit_single_line_galley(
                    ui.painter(),
                    l_loc(
                        loc,
                        "可在「设置 → 常用工具 → 复制记录」添加常用回复、地址或邮箱",
                        "Add quick replies, addresses, or emails in Settings",
                    ),
                    tfont(Surface::Panel, TypeRole::Footnote, s),
                    skin.text_muted,
                    inner_w,
                );
                paint_crisp_galley(
                    ui.painter(),
                    Pos2::new(er.center().x - g_s.size().x * 0.5, er.top() + 55.0 * s),
                    g_s,
                    skin.text_muted,
                );
                let row_r = Rect::from_min_size(
                    Pos2::new(er.left(), er.bottom() - 22.0 * s),
                    Vec2::new(er.width(), 20.5 * s),
                );
                ui.allocate_new_ui(egui::UiBuilder::new().max_rect(row_r), |ui| {
                    ui.with_layout(egui::Layout::top_down(egui::Align::Center), |ui| {
                        if clip_pill_btn(
                            ui,
                            l_loc(loc, "去添加短语", "Add Snippet"),
                            TypeRole::Caption,
                            Weight::Medium,
                            20.5 * s,
                            10.0 * s,
                            dom.chip_bg,
                            dom.chip_hover,
                            skin.text_primary,
                            s,
                        )
                        .clicked()
                        {
                            out.commands.push(StageCommand::OpenSettingsSection(
                                SettingsSection::Clipboard,
                            ));
                            *close_now = true;
                        }
                    });
                });
                return;
            }
            let row_h = CLIP_ROW_HEIGHT * s;
            let mut picked_snippet: Option<(String, bool)> = None;
            let scroll_out = egui::ScrollArea::vertical()
                .id_salt("peeko_clipboard_snippets")
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                .max_height(row_h * CLIP_VISIBLE_ROWS as f32)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    for snip in snippets {
                        let row_w = ui.available_width();
                        let (row, _) =
                            ui.allocate_exact_size(Vec2::new(row_w, row_h), Sense::hover());
                        if !ui.is_rect_visible(row) {
                            continue;
                        }
                        let row_hovered = ui.rect_contains_pointer(row);
                        let copy_w = 28.0 * s;
                        let body_rect = if row_hovered {
                            Rect::from_min_max(
                                row.min,
                                Pos2::new(row.right() - copy_w, row.bottom()),
                            )
                        } else {
                            row
                        };
                        let click = ui
                            .interact(
                                body_rect,
                                ui.id().with(("clip_snip", &snip.id)),
                                Sense::click(),
                            )
                            .on_hover_cursor(CursorIcon::PointingHand);
                        paint_clip_divider(ui.painter(), row, theme, s);
                        let cy = row.center().y;
                        let label_text = if snip.title.trim().is_empty() {
                            snip.text.lines().next().unwrap_or_default().to_owned()
                        } else {
                            format!(
                                "{} · {}",
                                snip.title.trim(),
                                snip.text.lines().next().unwrap_or_default()
                            )
                        };
                        let g = fit_single_line_galley(
                            ui.painter(),
                            &label_text,
                            tfont(Surface::Panel, TypeRole::Body, s),
                            theme.primary,
                            (row.width() - 36.0 * s).max(40.0),
                        );
                        paint_crisp_galley(
                            ui.painter(),
                            Pos2::new(row.left() + 8.0 * s, cy - g.mesh_bounds.center().y),
                            g,
                            theme.primary,
                        );
                        if row_hovered {
                            let copy_r = Rect::from_center_size(
                                Pos2::new(row.right() - 14.0 * s, cy),
                                Vec2::splat(22.0 * s),
                            );
                            let copy_resp = ui
                                .interact(
                                    copy_r,
                                    ui.id().with(("clip_snip_copy", &snip.id)),
                                    Sense::click(),
                                )
                                .on_hover_cursor(CursorIcon::PointingHand);
                            if copy_resp.hovered() {
                                ui.painter().rect_filled(
                                    copy_r,
                                    6.0 * s,
                                    theme.primary.gamma_multiply(0.11),
                                );
                            }
                            paint_copy_icon(
                                ui.painter(),
                                copy_r.center(),
                                6.0 * s,
                                if copy_resp.hovered() {
                                    theme.primary
                                } else {
                                    theme.secondary
                                },
                                s,
                            );
                            if copy_resp.clicked() {
                                picked_snippet = Some((snip.text.clone(), false));
                            }
                        }
                        if click.clicked() {
                            picked_snippet =
                                Some((snip.text.clone(), body.settings.clipboard_click_to_paste));
                        }
                    }
                });
            if scroll_out.content_size.y > scroll_out.inner_rect.height() + 1.0
                && ui.rect_contains_pointer(scroll_out.inner_rect)
            {
                super::mark_panel_wheel_owned(ui.ctx());
            }
            if let Some((text, direct_paste)) = picked_snippet {
                if direct_paste {
                    out.commands.push(StageCommand::PasteBackClipboard(text));
                } else if copy_from_history(&text) {
                    out.commands.push(StageCommand::NotifyCopied(l_loc(
                        loc,
                        "已复制常用短语",
                        "Snippet copied",
                    )));
                } else {
                    out.commands.push(StageCommand::NotifyCopied(l_loc(
                        loc,
                        "复制失败，请重试",
                        "Copy failed, try again",
                    )));
                }
                *close_now = true;
            }
            return;
        }

        let mut filtered = entries
            .iter()
            .filter(|entry| filter.matches(entry))
            .peekable();

        if filtered.peek().is_none() {
            let (headline, subtitle) = match filter {
                ClipFilter::All => (
                    l_loc(loc, "复制过的文字会出现在这里", "Copied items appear here"),
                    l_loc(
                        loc,
                        "本机留存 · 自动跳过密码管理器敏感项",
                        "Local only · Skips password managers",
                    ),
                ),
                ClipFilter::Favorites => (
                    l_loc(loc, "还没有收藏常用片段", "No favorite clips yet"),
                    l_loc(
                        loc,
                        "悬停记录点爱心收藏，清空历史时也会保留",
                        "Hover a clip and click ♥ to keep it when clearing",
                    ),
                ),
                ClipFilter::Snippets => unreachable!(),
                ClipFilter::Links => (
                    l_loc(loc, "还没有收纳网页链接", "No links saved yet"),
                    l_loc(
                        loc,
                        "复制 http / https 网址后会自动归入此处",
                        "Copied http/https URLs appear here",
                    ),
                ),
                ClipFilter::Code => (
                    l_loc(loc, "还没有收纳代码片段", "No code snippets yet"),
                    l_loc(
                        loc,
                        "复制多行代码、JSON 或终端命令后自动归入此处",
                        "Multi-line code, JSON, or commands appear here",
                    ),
                ),
                ClipFilter::Images => (
                    l_loc(loc, "还没有收纳截图与图片", "No images saved yet"),
                    l_loc(
                        loc,
                        "截图或复制图片后会自动收纳并支持一键复制",
                        "Screenshots and copied images appear here",
                    ),
                ),
            };
            let show_reset = filter != ClipFilter::All && !entries.is_empty();
            let empty_h = if show_reset { 96.0 * s } else { 82.0 * s };
            let avail_w = ui.available_width().max(140.0 * s);
            let (er, _) = ui.allocate_exact_size(Vec2::new(avail_w, empty_h), Sense::hover());
            let inner_w = (er.width() - 18.0 * s).max(60.0);

            island_paint::paint_clipboard_icon(
                ui.painter(),
                Pos2::new(er.center().x, er.top() + 19.0 * s),
                22.0 * s,
                skin.text_secondary,
                dom.chip_bg,
            );
            let g_h = fit_single_line_galley(
                ui.painter(),
                headline,
                tfont(Surface::Panel, TypeRole::Headline, s),
                skin.text_primary,
                inner_w,
            );
            paint_crisp_galley(
                ui.painter(),
                Pos2::new(er.center().x - g_h.size().x * 0.5, er.top() + 39.0 * s),
                g_h,
                skin.text_primary,
            );
            let g_s = fit_single_line_galley(
                ui.painter(),
                subtitle,
                tfont(Surface::Panel, TypeRole::Footnote, s),
                skin.text_muted,
                inner_w,
            );
            paint_crisp_galley(
                ui.painter(),
                Pos2::new(er.center().x - g_s.size().x * 0.5, er.top() + 56.0 * s),
                g_s,
                skin.text_muted,
            );
            if show_reset {
                let row_r = Rect::from_min_size(
                    Pos2::new(er.left(), er.bottom() - 22.0 * s),
                    Vec2::new(er.width(), 20.5 * s),
                );
                let mut reset = false;
                ui.allocate_new_ui(egui::UiBuilder::new().max_rect(row_r), |ui| {
                    ui.with_layout(egui::Layout::top_down(egui::Align::Center), |ui| {
                        if clip_pill_btn(
                            ui,
                            l_loc(loc, "查看全部记录", "Show All"),
                            TypeRole::Caption,
                            Weight::Medium,
                            20.5 * s,
                            10.0 * s,
                            dom.chip_bg,
                            dom.chip_hover,
                            skin.text_primary,
                            s,
                        )
                        .clicked()
                        {
                            reset = true;
                        }
                    });
                });
                if reset {
                    self.clipboard_tab.filter = ClipFilter::All;
                    self.clipboard_tab.reset_interaction();
                    self.current_panel_size_pt = None;
                    self.measured_tab_panel_h = None;
                }
            }
            return;
        }

        let mut picked_action: Option<(ClipEntry, RowAction)> = None;
        let now_ts = body.now.timestamp();
        let row_h = CLIP_ROW_HEIGHT * s;

        let scroll_out = egui::ScrollArea::vertical()
            .id_salt(("peeko_clipboard_rows", filter))
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
            .max_height(row_h * CLIP_VISIBLE_ROWS as f32)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                for entry in filtered {
                    let row_w = ui.available_width();
                    let (row, _) = ui.allocate_exact_size(Vec2::new(row_w, row_h), Sense::hover());
                    if !ui.is_rect_visible(row) {
                        continue;
                    }
                    let thumb = entry
                        .image
                        .and_then(|img| self.clipboard_tab.thumbnail(body.clip_svc, ui.ctx(), img));
                    let id = ui
                        .id()
                        .with(("clip_row", &entry.text, entry.image.map(|img| img.id)));
                    if let Some(action) =
                        clipboard_row(ui, row, id, entry, thumb, now_ts, theme, s)
                    {
                        picked_action = Some((entry.clone(), action));
                    }
                }
            });
        if scroll_out.content_size.y > scroll_out.inner_rect.height() + 1.0
            && ui.rect_contains_pointer(scroll_out.inner_rect)
        {
            super::mark_panel_wheel_owned(ui.ctx());
        }

        if let Some((entry, action)) = picked_action {
            match action {
                RowAction::Favorite | RowAction::Remove => {
                    let mut history = body.clip_svc.lock();
                    if let Some(pos) = history.items.iter().position(|cur| same_clip(cur, &entry)) {
                        match action {
                            RowAction::Favorite => {
                                if history.toggle_pin(pos) {
                                    ui.ctx().request_repaint();
                                }
                            }
                            RowAction::Remove => {
                                history.remove(pos);
                                ui.ctx().request_repaint();
                            }
                            RowAction::Activate | RowAction::CopyOnly => unreachable!(),
                        }
                    }
                    self.measured_tab_panel_h = None;
                }
                RowAction::Activate => {
                    let paste = body.settings.clipboard_click_to_paste;
                    if let Some(image) = entry.image {
                        out.commands.push(StageCommand::RestoreClipboardImage { image, paste });
                    } else if paste {
                        out.commands
                            .push(StageCommand::PasteBackClipboard(entry.text));
                    } else if copy_from_history(&entry.text) {
                        out.commands.push(StageCommand::NotifyCopied(l_loc(
                            loc,
                            "已复制剪贴板内容",
                            "Copied to clipboard",
                        )));
                    } else {
                        out.commands.push(StageCommand::NotifyCopied(l_loc(
                            loc,
                            "复制失败，请重试",
                            "Copy failed, try again",
                        )));
                    }
                    *close_now = true;
                }
                RowAction::CopyOnly => {
                    if let Some(image) = entry.image {
                        out.commands.push(StageCommand::RestoreClipboardImage {
                            image,
                            paste: false,
                        });
                    } else if copy_from_history(&entry.text) {
                        out.commands.push(StageCommand::NotifyCopied(l_loc(
                            loc,
                            "已复制剪贴板内容",
                            "Copied to clipboard",
                        )));
                    } else {
                        out.commands.push(StageCommand::NotifyCopied(l_loc(
                            loc,
                            "复制失败，请重试",
                            "Copy failed, try again",
                        )));
                    }
                    *close_now = true;
                }
            }
        }
    }
}

fn same_clip(a: &ClipEntry, b: &ClipEntry) -> bool {
    match (a.image, b.image) {
        (Some(a), Some(b)) => a.id == b.id,
        (None, None) => a.text == b.text,
        _ => false,
    }
}

fn is_clip_path(text: &str) -> bool {
    let path = text.trim_matches('"');
    if path.contains(['\r', '\n']) {
        return false;
    }
    let bytes = path.as_bytes();
    matches!(bytes, [drive, b':', b'\\' | b'/', ..] if drive.is_ascii_alphabetic())
        || path.strip_prefix(r"\\").is_some_and(|tail| {
            tail.split_once('\\')
                .is_some_and(|(host, share)| !host.is_empty() && !share.is_empty())
        })
}

fn paint_clip_divider(painter: &egui::Painter, rect: Rect, theme: ClipboardPageTheme, s: f32) {
    painter.hline(
        (rect.left() + 2.0 * s)..=(rect.right() - 2.0 * s),
        rect.bottom() - 0.5 * s,
        Stroke::new(0.6 * s, theme.secondary.gamma_multiply(0.37)),
    );
}

fn clip_time_label_loc(entry: &ClipEntry, now: i64, loc: AppLocale) -> String {
    if !loc.is_english() {
        return entry.time_label(now);
    }
    let Some(copied) = entry.copied_at else {
        return entry.at.clone();
    };
    let minutes = now.saturating_sub(copied).max(0) / 60;
    match minutes {
        0 => "Now".into(),
        1..=59 => format!("{minutes}m ago"),
        60..=1439 => format!("{}h ago", minutes / 60),
        _ => format!("{}d ago", minutes / 1440),
    }
}

#[allow(clippy::too_many_arguments)]
fn clipboard_row(
    ui: &egui::Ui,
    row: Rect,
    id: Id,
    entry: &ClipEntry,
    texture: Option<TextureId>,
    now: i64,
    theme: ClipboardPageTheme,
    s: f32,
) -> Option<RowAction> {
    let loc = active_locale(ui.ctx());
    let painter = ui.painter();
    let actions_w = 82.0 * s;
    let split_x = row.right() - actions_w;
    let row_hovered = ui.rect_contains_pointer(row);

    let body_rect = if row_hovered {
        Rect::from_min_max(row.min, Pos2::new(split_x, row.bottom()))
    } else {
        row
    };
    let row_click = ui
        .interact(body_rect, id, Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    row_click.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::WidgetType::Button,
            true,
            l_loc(loc, "复制剪贴板记录", "Copy clip"),
        )
    });

    // 取消整行高亮底色，仅保留清爽极细分割线
    paint_clip_divider(painter, row, theme, s);

    let cy = row.center().y;
    let icon_center = Pos2::new(row.left() + 23.0 * s, cy);
    let label_left = row.left() + 47.0 * s;
    let preview_rect = Rect::from_min_max(
        Pos2::new(label_left, row.top()),
        Pos2::new((split_x - 5.0 * s).max(label_left), row.bottom()),
    );
    let font = tfont(Surface::Panel, TypeRole::Body, s);
    let mut job = LayoutJob::default();
    if let Some(image) = entry.image {
        paint_clip_thumbnail(painter, icon_center, image, texture, theme, s);
        job.append(
            &format!(
                "{} {}×{}",
                l_loc(loc, "图片", "Image"),
                image.width,
                image.height
            ),
            0.0,
            TextFormat::simple(font, theme.primary),
        );
    } else {
        let trimmed = entry.text.trim();
        let kind = classify_clip_text(trimmed);
        let path = is_clip_path(trimmed);
        paint_clip_type(painter, icon_center, kind, path, theme, s);
        if let ClipKind::Url { host_end } = kind {
            let (host, path) = trimmed.split_at(host_end);
            let hostname = host.split_once("://").map_or(host, |(_, domain)| domain);
            job.append(
                hostname,
                0.0,
                TextFormat::simple(font.clone(), theme.accent),
            );
            job.append(path, 0.0, TextFormat::simple(font, theme.secondary));
        } else {
            job.append(
                trimmed.lines().next().unwrap_or_default(),
                0.0,
                TextFormat::simple(
                    if kind == ClipKind::Code {
                        tfont(Surface::Panel, TypeRole::Code, s)
                    } else {
                        font
                    },
                    theme.primary,
                ),
            );
        }
    }
    if preview_rect.is_positive() {
        job.wrap.max_width = preview_rect.width();
        job.wrap.max_rows = 1;
        job.wrap.break_anywhere = true;
        job.wrap.overflow_character = Some('…');
        let galley = painter.layout_job(job);
        paint_crisp_galley(
            &painter.with_clip_rect(preview_rect),
            Pos2::new(label_left, cy - galley.mesh_bounds.center().y),
            galley,
            theme.primary,
        );
    }

    if !row_hovered {
        let time = fit_single_line_galley(
            painter,
            &clip_time_label_loc(entry, now, loc),
            tfont(Surface::Panel, TypeRole::Footnote, s),
            theme.secondary,
            actions_w - 6.0 * s,
        );
        paint_crisp_galley(
            painter,
            Pos2::new(
                row.right() - 9.0 * s - time.size().x,
                cy - time.mesh_bounds.center().y,
            ),
            time,
            theme.secondary,
        );
        return row_click.clicked().then_some(RowAction::Activate);
    }

    // 悬停即展示 3 枚纯矢量图标按钮：爱心收藏 · 复制 · 删除
    let btn_size = Vec2::splat(22.0 * s);
    let fav_rect = Rect::from_center_size(Pos2::new(row.right() - 64.0 * s, cy), btn_size);
    let copy_rect = Rect::from_center_size(Pos2::new(row.right() - 39.0 * s, cy), btn_size);
    let del_rect = Rect::from_center_size(Pos2::new(row.right() - 14.0 * s, cy), btn_size);

    let favorite = ui
        .interact(fav_rect, id.with("favorite"), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    favorite.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::Button,
            true,
            entry.pinned,
            if entry.pinned {
                l_loc(loc, "取消常用", "Unfavorite")
            } else {
                l_loc(loc, "加入常用", "Favorite")
            },
        )
    });
    if favorite.hovered() || favorite.has_focus() {
        painter.rect_filled(fav_rect, 6.0 * s, theme.primary.gamma_multiply(0.11));
    }
    let heart_ink = if entry.pinned {
        theme.heart_filled
    } else if favorite.hovered() || favorite.has_focus() {
        theme.primary
    } else {
        theme.secondary
    };
    paint_heart_icon(painter, fav_rect.center(), 6.3 * s, entry.pinned, heart_ink, s);

    let copy = ui
        .interact(copy_rect, id.with("copy"), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    copy.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::WidgetType::Button,
            true,
            l_loc(loc, "复制", "Copy"),
        )
    });
    if copy.hovered() || copy.has_focus() {
        painter.rect_filled(copy_rect, 6.0 * s, theme.primary.gamma_multiply(0.11));
    }
    let copy_ink = if copy.hovered() || copy.has_focus() {
        theme.primary
    } else {
        theme.secondary
    };
    paint_copy_icon(painter, copy_rect.center(), 6.0 * s, copy_ink, s);

    let remove = ui
        .interact(del_rect, id.with("remove"), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    remove.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::WidgetType::Button,
            true,
            l_loc(loc, "删除记录", "Delete"),
        )
    });
    if remove.hovered() || remove.has_focus() {
        painter.rect_filled(del_rect, 6.0 * s, theme.danger.gamma_multiply(0.14));
    }
    let del_ink = if remove.hovered() || remove.has_focus() {
        theme.danger
    } else {
        theme.secondary
    };
    paint_trash_icon(painter, del_rect.center(), 6.1 * s, del_ink, s);

    if remove.clicked() {
        Some(RowAction::Remove)
    } else if copy.clicked() {
        Some(RowAction::CopyOnly)
    } else if row_click.clicked() {
        Some(RowAction::Activate)
    } else if favorite.clicked() {
        Some(RowAction::Favorite)
    } else {
        None
    }
}

/// 绘制圆润饱满的标准矢量爱心（双段光滑三次贝塞尔 + 圆头端点，彻底消除尖角斜接毛刺）。
fn paint_heart_icon(
    painter: &egui::Painter,
    center: Pos2,
    r: f32,
    filled: bool,
    color: Color32,
    s: f32,
) {
    let pt = |x: f32, y: f32| Pos2::new(center.x + x * r, center.y + y * r);
    let cubic = |p0: Pos2, p1: Pos2, p2: Pos2, p3: Pos2, steps: usize, out: &mut Vec<Pos2>| {
        for i in 1..=steps {
            let t = i as f32 / steps as f32;
            let u = 1.0 - t;
            let v = p0.to_vec2() * (u * u * u)
                + p1.to_vec2() * (3.0 * u * u * t)
                + p2.to_vec2() * (3.0 * u * t * t)
                + p3.to_vec2() * (t * t * t);
            out.push(v.to_pos2());
        }
    };

    let top = pt(0.0, -0.42);
    let left_mid = pt(-0.96, -0.18);
    let right_mid = pt(0.96, -0.18);
    let bottom = pt(0.0, 0.86);

    let mut left_half = vec![top];
    cubic(top, pt(-0.30, -0.94), pt(-0.98, -0.82), left_mid, 10, &mut left_half);
    cubic(left_mid, pt(-0.94, 0.30), pt(-0.46, 0.60), bottom, 10, &mut left_half);

    let mut right_half = vec![top];
    cubic(top, pt(0.30, -0.94), pt(0.98, -0.82), right_mid, 10, &mut right_half);
    cubic(right_mid, pt(0.94, 0.30), pt(0.46, 0.60), bottom, 10, &mut right_half);

    if filled {
        let mut contour = Vec::with_capacity(left_half.len() + right_half.len());
        contour.extend_from_slice(&left_half);
        for &p in right_half.iter().rev().skip(1) {
            contour.push(p);
        }
        let px = 1.0 / painter.ctx().pixels_per_point().max(0.5);
        let aa = (0.85 * px).min(r * 0.25);
        let mut mesh = egui::Mesh::default();
        let hub = pt(0.0, 0.08);
        mesh.colored_vertex(hub, color);
        for &p in &contour {
            mesh.colored_vertex(p, color);
        }
        let n = contour.len() as u32;
        let outer_start = mesh.vertices.len() as u32;
        for &p in &contour {
            let out = (p - hub).normalized();
            mesh.colored_vertex(p + out * aa, Color32::TRANSPARENT);
        }
        for i in 0..n {
            let next = (i + 1) % n;
            mesh.add_triangle(0, 1 + i, 1 + next);
            mesh.add_triangle(1 + i, 1 + next, outer_start + next);
            mesh.add_triangle(1 + i, outer_start + next, outer_start + i);
        }
        painter.add(egui::Shape::mesh(mesh));
        return;
    }

    let sw = (1.38 * s).max(1.1);
    let st = Stroke::new(sw, color);
    painter.add(egui::Shape::line(left_half, st));
    painter.add(egui::Shape::line(right_half, st));
}

/// 绘制等比例双层圆角文档复制图标（前后两页同尺寸、同圆角，清晰工整）。
fn paint_copy_icon(painter: &egui::Painter, center: Pos2, r: f32, color: Color32, s: f32) {
    let sw = (1.32 * s).max(1.05);
    let st = Stroke::new(sw, color);
    let sheet_w = r * 1.18;
    let sheet_h = r * 1.32;
    let off = Vec2::new(r * 0.25, r * 0.24);
    let cr = (1.55 * s).min(sheet_w * 0.24);

    // 前页：完整圆角矩形（偏右下）
    let front = Rect::from_center_size(center + off, Vec2::new(sheet_w, sheet_h));
    painter.rect_stroke(front, cr, st, egui::StrokeKind::Middle);

    // 后页：同尺寸同圆角，仅绘出左上露出部分的平滑圆角 L 形轮廓
    let back = Rect::from_center_size(center - off, Vec2::new(sheet_w, sheet_h));
    let arc_c = Pos2::new(back.left() + cr, back.top() + cr);
    let mut pts = Vec::with_capacity(10);
    // 左边下端点（留出与前页的干净间距）
    let left_end = Pos2::new(back.left(), (back.bottom() - cr * 0.45).min(front.bottom() - cr * 1.4));
    let top_end = Pos2::new((back.right() - cr * 0.45).min(front.right() - cr * 1.4), back.top());
    pts.push(left_end);
    for i in 0..=5 {
        let a = std::f32::consts::PI + (i as f32 / 5.0) * std::f32::consts::FRAC_PI_2;
        pts.push(arc_c + Vec2::new(cr * a.cos(), cr * a.sin()));
    }
    pts.push(top_end);
    painter.add(egui::Shape::line(pts, st));
    painter.circle_filled(left_end, sw * 0.48, color);
    painter.circle_filled(top_end, sw * 0.48, color);
}

/// 绘制极简垃圾桶删除矢量图标。
fn paint_trash_icon(painter: &egui::Painter, center: Pos2, r: f32, color: Color32, s: f32) {
    let st = Stroke::new((1.30 * s).max(1.05), color);
    let inner_st = Stroke::new((1.10 * s).max(0.9), color);
    // 桶盖横条与顶提手
    let lid_y = center.y - r * 0.56;
    painter.line_segment(
        [
            Pos2::new(center.x - r * 0.84, lid_y),
            Pos2::new(center.x + r * 0.84, lid_y),
        ],
        st,
    );
    painter.add(egui::Shape::line(
        vec![
            Pos2::new(center.x - r * 0.32, lid_y),
            Pos2::new(center.x - r * 0.24, center.y - r * 0.92),
            Pos2::new(center.x + r * 0.24, center.y - r * 0.92),
            Pos2::new(center.x + r * 0.32, lid_y),
        ],
        st,
    ));
    // 桶身（微收腰）
    painter.add(egui::Shape::line(
        vec![
            Pos2::new(center.x - r * 0.62, lid_y + r * 0.16),
            Pos2::new(center.x - r * 0.48, center.y + r * 0.92),
            Pos2::new(center.x + r * 0.48, center.y + r * 0.92),
            Pos2::new(center.x + r * 0.62, lid_y + r * 0.16),
        ],
        st,
    ));
    // 桶内双竖筋
    for dx in [-0.20_f32, 0.20] {
        painter.line_segment(
            [
                Pos2::new(center.x + r * dx, center.y - r * 0.14),
                Pos2::new(center.x + r * dx * 0.85, center.y + r * 0.58),
            ],
            inner_st,
        );
    }
}

fn paint_clip_thumbnail(
    painter: &egui::Painter,
    center: Pos2,
    image: ClipImage,
    texture: Option<TextureId>,
    theme: ClipboardPageTheme,
    s: f32,
) {
    let frame = Rect::from_center_size(center, Vec2::new(37.0 * s, 20.0 * s));
    if let Some(texture) = texture {
        let size = Vec2::new(image.width as f32, image.height as f32);
        let ratio = (frame.width() / size.x).min(frame.height() / size.y);
        let image_rect = Rect::from_center_size(center, size * ratio);
        painter.image(
            texture,
            image_rect,
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
            Color32::WHITE,
        );
        painter.rect_stroke(
            image_rect,
            1.2 * s,
            Stroke::new(
                (1.0_f32 * s).max(1.0_f32),
                active_desktop_skin(painter.ctx()).stage_border,
            ),
            egui::StrokeKind::Inside,
        );
    } else {
        let r = Rect::from_center_size(center, Vec2::new(17.5 * s, 14.0 * s));
        let stroke = Stroke::new(1.3 * s, theme.secondary);
        painter.rect_stroke(r, 2.2 * s, stroke, egui::StrokeKind::Inside);
        painter.circle_filled(center + Vec2::new(-3.5, -2.2) * s, 1.2 * s, theme.secondary);
        painter.add(egui::Shape::line(
            vec![
                center + Vec2::new(-6.1, 4.0) * s,
                center + Vec2::new(1.5, -0.5) * s,
                center + Vec2::new(6.2, 3.0) * s,
            ],
            stroke,
        ));
    }
}

fn paint_clip_type(
    painter: &egui::Painter,
    center: Pos2,
    kind: ClipKind,
    path: bool,
    theme: ClipboardPageTheme,
    s: f32,
) {
    let at = |x, y| center + Vec2::new(x, y) * s;
    let line = |points: &[(f32, f32)], color| {
        painter.add(egui::Shape::line(
            points.iter().map(|&(x, y)| at(x, y)).collect(),
            Stroke::new(1.35 * s, color),
        ));
    };
    let ink = theme.secondary;
    match kind {
        _ if path => {
            let gold = Color32::from_rgb(0xDC, 0xA2, 0x39);
            let folder = vec![
                at(-7.9, 5.5),
                at(-7.9, -6.0),
                at(-2.4, -6.0),
                at(0.0, -3.5),
                at(7.9, -3.5),
                at(7.9, 5.5),
            ];
            painter.add(egui::Shape::convex_polygon(
                vec![at(-7.9, -3.5), at(7.9, -3.5), at(7.9, 5.5), at(-7.9, 5.5)],
                mix_tint(theme.primary, gold, 0.58),
                Stroke::NONE,
            ));
            painter.add(egui::Shape::closed_line(
                folder,
                Stroke::new(1.35 * s, gold),
            ));
        }
        ClipKind::Url { .. } => {
            let transform = |x: f32, y: f32| {
                (
                    (x + y) * std::f32::consts::FRAC_1_SQRT_2,
                    (y - x) * std::f32::consts::FRAC_1_SQRT_2,
                )
            };
            for sign in [-1.0, 1.0] {
                let half = [
                    (1.8, 2.5),
                    (5.5, 2.5),
                    (7.4, 1.4),
                    (7.7, 0.0),
                    (7.4, -1.4),
                    (5.5, -2.5),
                    (1.8, -2.5),
                ];
                let points = half.map(|(x, y)| transform(sign * x, y));
                line(&points, theme.accent);
            }
            line(&[transform(-2.7, 0.0), transform(2.7, 0.0)], theme.accent);
        }
        ClipKind::Code => {
            line(&[(-4.2, -3.8), (-7.6, 0.0), (-4.2, 3.8)], ink);
            line(&[(4.2, -3.8), (7.6, 0.0), (4.2, 3.8)], ink);
            line(&[(1.8, -5.7), (-1.8, 5.7)], ink);
        }
        ClipKind::Color(r, g, b) => {
            let rect = Rect::from_center_size(center, Vec2::splat(11.5 * s));
            painter.rect_filled(rect, 2.5 * s, Color32::from_rgb(r, g, b));
            painter.rect_stroke(
                rect,
                2.5 * s,
                Stroke::new((1.0_f32 * s).max(1.0_f32), ink),
                egui::StrokeKind::Inside,
            );
        }
        ClipKind::Text => {
            line(
                &[
                    (-5.5, -7.5),
                    (2.5, -7.5),
                    (5.6, -4.4),
                    (5.6, 7.5),
                    (-5.5, 7.5),
                    (-5.5, -7.5),
                ],
                ink,
            );
            line(&[(-3.1, -1.6), (3.1, -1.6)], ink);
            line(&[(-3.1, 1.1), (3.1, 1.1)], ink);
            line(&[(-3.1, 3.8), (1.6, 3.8)], ink);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assist::safe_clipboard::ClipboardHistory;
    use crate::config::DesktopSkinPreset;

    #[test]
    fn clipboard_redesign_only_overrides_the_four_requested_presets() {
        use DesktopSkinPreset::*;
        for (preset, accent, fill) in [
            (ClassicBlack, [0x7E, 0xD8, 0xE6], [0x7E, 0xD8, 0xE6]),
            (WarmPorcelain, [0x36, 0x5F, 0x78], [0xFF, 0xF9, 0xF0]),
            (MistMica, [0x57, 0x53, 0xAA], [0xFF, 0xFF, 0xFF]),
            (FluidCloud, [0xF2, 0xD3, 0x9B], [0xF2, 0xD3, 0x9B]),
        ] {
            let skin = DesktopSkinPalette::resolve(preset, 980, false);
            let theme = clipboard_page_theme(preset, &skin);
            assert_eq!(
                theme.accent,
                Color32::from_rgb(accent[0], accent[1], accent[2])
            );
            assert_eq!(
                theme.paste_fill,
                Color32::from_rgb(fill[0], fill[1], fill[2])
            );
            assert_eq!(
                theme.selected.a(),
                if preset == FluidCloud { 36 } else { 255 }
            );
            assert_eq!(theme.primary.a(), 255);
        }

        for preset in [MochaNight, SakuraMist, FollowDaylight] {
            let skin = DesktopSkinPalette::resolve(preset, 980, false);
            let theme = clipboard_page_theme(preset, &skin);
            assert_eq!(theme.primary, skin.text_primary);
            assert_eq!(
                theme.accent,
                page_domain_colors(PawTab::Clipboard, &skin).accent
            );
        }
    }

    #[test]
    fn clipboard_hover_icons_favorite_copy_delete_and_inline_clear_all() {
        let ctx = egui::Context::default();
        crate::ui::theme::install_fonts_and_theme(&ctx);
        let long_link = format!("https://example.com/{}", "long-link-segment/".repeat(28));
        let path = r"D:\workspace\Project Notes";
        let clip_svc = SafeClipboardService::start(false, || {});
        let mut history = ClipboardHistory::default();
        assert!(history.push(path, "10:41"));
        assert!(history.push(&long_link, "10:42"));
        assert!(history.push("记录正文", "10:43"));
        history.items.insert(
            0,
            ClipEntry {
                image: Some(
                    serde_json::from_value(serde_json::json!({
                        "id": 99, "width": 450, "height": 214, "bytes": 10,
                    }))
                    .unwrap(),
                ),
                text: String::new(),
                at: "10:44".into(),
                pinned: false,
                source_app: String::new(),
                copied_at: None,
            },
        );
        *clip_svc.lock() = history;

        let settings = Settings {
            safe_clipboard_enabled: true,
            desktop_skin: DesktopSkinPreset::ClassicBlack,
            ..Default::default()
        };
        let mut daily = DailyState::default();
        let weather = WeatherPairSnapshot::default();
        let bag = PawBagSummary {
            icon: PawBagIcon::Paw,
            has_more_dot: false,
            hover_tooltip: String::new(),
            items: Vec::new(),
        };
        let mut panel = PawPanelState::default();
        let panel_right = std::cell::Cell::new(0.0_f32);
        let mut frame = |hover: Option<Pos2>, click: Option<Pos2>| {
            let mut events = Vec::new();
            if let Some(pos) = hover {
                events.push(egui::Event::PointerMoved(pos));
            }
            if let Some(pos) = click {
                events.push(egui::Event::PointerMoved(pos));
                events.extend([true, false].map(|pressed| egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                }));
            }
            let mut out = PawFrameOutput::default();
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(450.0, 220.0))),
                events,
                ..Default::default()
            };
            let frame = ctx.run(raw, |ctx| {
                let body = PawPanelBodyData {
                    now: chrono::Local::now(),
                    settings: &settings,
                    daily: &mut daily,
                    pomo: Pomodoro::Idle,
                    sedentary_secs: 0.0,
                    weather: &weather,
                    clip_svc: &clip_svc,
                    recent_otps: &[],
                    media: None,
                    lyrics: None,
                    calendar: None,
                    bag: &bag,
                    unreads_count: 0,
                };
                egui::CentralPanel::default().show(ctx, |ui| {
                    panel_right.set(ui.max_rect().right());
                    panel.render_tab_clipboard(ui, &body, &mut false, &mut out);
                });
            });
            let drawn = frame
                .shapes
                .into_iter()
                .filter_map(|shape| match shape.shape {
                    egui::Shape::Text(text)
                        if shape
                            .clip_rect
                            .contains(text.pos + text.galley.mesh_bounds.center().to_vec2()) =>
                    {
                        Some((text.galley.text().to_owned(), text.visual_bounding_rect()))
                    }
                    _ => None,
                })
                .collect::<Vec<_>>();
            (drawn, out)
        };

        fn drawn_rect(drawn: &[(String, Rect)], prefix: &str) -> Rect {
            drawn
                .iter()
                .find(|(text, _)| text.starts_with(prefix))
                .unwrap_or_else(|| {
                    panic!(
                        "Missing {prefix:?} from {:?}",
                        drawn.iter().map(|(text, _)| text).collect::<Vec<_>>()
                    )
                })
                .1
        }

        let _ = frame(None, None);
        let (initial, _) = frame(None, None);
        let rows = ["图片 450×214", "记录正文", "example.com"]
            .map(|prefix| drawn_rect(&initial, prefix));
        assert!(rows
            .windows(2)
            .all(|pair| (pair[0].left() - pair[1].left()).abs() < 2.0));
        assert!(
            !initial.iter().any(|(text, _)| text.starts_with(path)),
            "剪贴板可视区收敛为 3 条，第 4 条应位于滚动区下方"
        );
        assert!(is_clip_path(path));
        assert!(is_clip_path(r"\\server\share\文件"));
        assert!(!is_clip_path(&long_link));
        assert!(
            !initial.iter().any(|(text, _)| text == "贴回"),
            "已移除贴回文案按钮"
        );
        let clear_all = drawn_rect(&initial, "删除全部");
        let all_tab = drawn_rect(&initial, "全部");
        assert!(
            (clear_all.center().y - all_tab.center().y).abs() < 4.0
                && clear_all.left() > all_tab.right(),
            "删除全部应位于全部筛选行最右侧"
        );

        let right_x = panel_right.get();
        // 悬停图片行并点击复制图标 -> 触发 RestoreClipboardImage { paste: false }
        let img_copy_pos = Pos2::new(right_x - 39.0, rows[0].center().y);
        let _ = frame(Some(img_copy_pos), None);
        let (_, out) = frame(None, Some(img_copy_pos));
        assert!(out.commands.iter().any(|cmd| matches!(
            cmd,
            StageCommand::RestoreClipboardImage { image, paste } if image.id == 99 && !paste
        )));

        // 悬停长链接行并点击爱心图标 -> 加入常用
        let link_fav_pos = Pos2::new(right_x - 64.0, rows[2].center().y);
        let _ = frame(Some(link_fav_pos), None);
        let _ = frame(None, Some(link_fav_pos));
        assert!(clip_svc
            .lock()
            .items
            .iter()
            .any(|entry| entry.text == long_link && entry.pinned));

        // 切换到「常用」标签仅显示已收藏项
        let _ = frame(None, Some(drawn_rect(&initial, "常用").center()));
        let (favorites, _) = frame(None, None);
        assert!(favorites
            .iter()
            .any(|(text, _)| text.starts_with("example.com")));
        assert!(!favorites.iter().any(|(text, _)| text == "记录正文"));

        // 切回「全部」，悬停文字记录行并点击删除图标 -> 直接删除该行
        let _ = frame(None, Some(all_tab.center()));
        let (all, _) = frame(None, None);
        let note_rect = drawn_rect(&all, "记录正文");
        let note_del_pos = Pos2::new(right_x - 14.0, note_rect.center().y);
        let _ = frame(Some(note_del_pos), None);
        let _ = frame(None, Some(note_del_pos));
        assert!(!clip_svc.lock().items.iter().any(|entry| entry.text == "记录正文"));

        // 点击「全部」行最右边的「删除全部」 -> 原地出现「确认清空」 -> 仅保留常用收藏项
        let (before_clear, _) = frame(None, None);
        let _ = frame(None, Some(drawn_rect(&before_clear, "删除全部").center()));
        let (confirming, _) = frame(None, None);
        let _ = frame(None, Some(drawn_rect(&confirming, "确认清空").center()));
        let history = clip_svc.lock();
        assert_eq!(history.items.len(), 1);
        assert_eq!(history.items[0].text, long_link);
        assert!(history.items[0].pinned);
    }
}
