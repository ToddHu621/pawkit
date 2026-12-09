//! Paw bag tab visibility, drag-to-reorder grid, and preset selection card.

use super::super::navigation::setting_group_for_tab;
use super::super::widgets::{
    amber_tint, card_divider, layout_ellipsized_line, purple_tint, settings_card,
};
use super::super::{SettingsBookUi, SettingsSyncFlags};
use crate::config::{PawTab, Settings};
use crate::ui::i18n::{active_locale, l_loc, AppLocale};
use crate::ui::paw_panel::paint_tab_vector_icon;
use crate::ui::stage_view::StageCommand;
use crate::ui::theme::{
    mix_rgb, paint_crisp_galley, settings_dropdown, sfont, sfont_w, switch_response,
    themed_chip_button, SettingsPalette, TypeRole, Weight,
};
use eframe::egui::{self, Color32, CursorIcon, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};

fn paw_tab_label(loc: AppLocale, tab: PawTab) -> &'static str {
    if loc.is_english() {
        tab.label_for(loc)
    } else {
        tab.label()
    }
}

impl SettingsBookUi {
    pub(in crate::ui::settings_view) fn body_paw_pages(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        settings: &mut Settings,
        flags: &mut SettingsSyncFlags,
    ) {
        #[derive(Clone)]
        struct PageDrag(PawTab);

        let tab_icon_tint = |tab: PawTab| -> (Color32, Color32) {
            let (p_fg, p_bg) = purple_tint(pal);
            let (a_fg, a_bg) = amber_tint(pal);
            match tab {
                PawTab::Music => (pal.caramel, pal.caramel_soft),
                PawTab::Todo => (pal.sage, pal.sage_soft),
                PawTab::Water => (pal.sapphire, pal.sapphire_soft),
                PawTab::Focus => (pal.coral, pal.coral_soft),
                PawTab::Sedentary => (pal.sage, pal.sage_soft),
                PawTab::Weather => (pal.sapphire, pal.sapphire_soft),
                PawTab::Calendar => (pal.coral, pal.coral_soft),
                PawTab::Shelf => (pal.sage, pal.sage_soft),
                PawTab::Clipboard => (pal.caramel, pal.caramel_soft),
                PawTab::Mail => (a_fg, a_bg),
                PawTab::AiQuota => (p_fg, p_bg),
                PawTab::Care => (pal.caramel, pal.caramel_soft),
                PawTab::Wireless => (pal.sapphire, pal.sapphire_soft),
                PawTab::Stock => (pal.coral, pal.coral_soft),
                PawTab::Perf => (pal.sapphire, pal.sapphire_soft),
                PawTab::Toolbox => (pal.sage, pal.sage_soft),
            }
        };

        let loc = active_locale(ui.ctx());
        let mut visible = settings.effective_paw_enabled_tabs();
        let mut destination = None;
        let mut reordered = None;
        let mut toggle = None;

        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            let avail_w = ui.available_width().max(120.0);

            // 顶部说明 + 快捷预设 + 「打开时先看」紧凑整合栏
            ui.add(
                egui::Label::new(
                    egui::RichText::new(l_loc(
                        loc,
                        "选择要显示的工具（隐藏后提醒与同步仍继续运行）",
                        "Choose visible tools (reminders & sync keep running when hidden)",
                    ))
                    .font(sfont(TypeRole::Footnote))
                    .color(pal.muted),
                )
                .wrap(),
            );

            let render_presets = |ui: &mut egui::Ui, vis: &mut Vec<PawTab>| {
                if themed_chip_button(
                    ui,
                    l_loc(loc, "常用工具", "Core Tools"),
                    vis.as_slice() == PawTab::CORE_PRESET,
                    pal,
                )
                .clicked()
                {
                    *vis = PawTab::CORE_PRESET.to_vec();
                }
                if themed_chip_button(
                    ui,
                    l_loc(loc, "全部工具", "All Tools"),
                    vis.len() == PawTab::ALL.len(),
                    pal,
                )
                .clicked()
                {
                    *vis = PawTab::ALL.to_vec();
                }
                if themed_chip_button(ui, l_loc(loc, "恢复默认", "Reset Order"), false, pal)
                    .clicked()
                {
                    *vis = PawTab::ALL
                        .into_iter()
                        .filter(|tab| vis.contains(tab))
                        .collect();
                }
            };

            let render_default_picker =
                |ui: &mut egui::Ui, settings: &mut Settings, vis: &[PawTab], flags: &mut SettingsSyncFlags| {
                    let defaults: Vec<_> = vis
                        .iter()
                        .copied()
                        .map(|tab| (tab, paw_tab_label(loc, tab)))
                        .collect();
                    let mut current_default = if vis.contains(&settings.paw_default_tab) {
                        settings.paw_default_tab
                    } else {
                        vis.first().copied().unwrap_or(PawTab::Music)
                    };
                    if settings_dropdown(
                        ui,
                        "paw_default_tab_combo",
                        &mut current_default,
                        &defaults,
                        116.0,
                        pal,
                    ) {
                        settings.paw_default_tab = current_default;
                        flags.settings_changed = true;
                    }
                    ui.label(
                        egui::RichText::new(l_loc(loc, "打开时先看", "Default Tab"))
                            .font(sfont(TypeRole::Footnote))
                            .color(pal.muted),
                    );
                };

            if avail_w >= 460.0 {
                ui.allocate_ui_with_layout(
                    Vec2::new(avail_w, 28.0),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ui.set_max_width(avail_w);
                        ui.spacing_mut().item_spacing.x = 6.0;
                        render_presets(ui, &mut visible);
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            render_default_picker(ui, settings, &visible, flags);
                        });
                    },
                );
            } else {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                    render_presets(ui, &mut visible);
                });
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    ui.label(
                        egui::RichText::new(l_loc(loc, "打开时先看", "Default Tab"))
                            .font(sfont(TypeRole::Footnote))
                            .color(pal.muted),
                    );
                    let defaults: Vec<_> = visible
                        .iter()
                        .copied()
                        .map(|tab| (tab, paw_tab_label(loc, tab)))
                        .collect();
                    let mut current_default = if visible.contains(&settings.paw_default_tab) {
                        settings.paw_default_tab
                    } else {
                        visible.first().copied().unwrap_or(PawTab::Music)
                    };
                    if settings_dropdown(
                        ui,
                        "paw_default_tab_combo",
                        &mut current_default,
                        &defaults,
                        116.0,
                        pal,
                    ) {
                        settings.paw_default_tab = current_default;
                        flags.settings_changed = true;
                    }
                });
            }

            card_divider(ui, pal);

            // 响应式 2 列卡片网格（窄窗自动降为 1 列，960×680 与 820×560 均零溢出）
            let rows: Vec<_> = visible
                .iter()
                .copied()
                .chain(PawTab::ALL.into_iter().filter(|tab| !visible.contains(tab)))
                .collect();
            let grid_w = ui.available_width().max(120.0);
            let cols = if grid_w >= 520.0 { 2usize } else { 1usize };
            let col_gap = 10.0_f32;
            let row_gap = 8.0_f32;
            let card_w = if cols == 2 {
                ((grid_w - col_gap) * 0.5).floor().max(220.0)
            } else {
                grid_w
            };
            let card_h = 46.0_f32;

            for (row_idx, chunk) in rows.chunks(cols).enumerate() {
                if row_idx > 0 {
                    ui.add_space(row_gap);
                }
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = col_gap;
                    for &tab in chunk {
                        let index = visible.iter().position(|item| *item == tab);
                        let shown = index.is_some();
                        let is_default = shown && settings.paw_default_tab == tab;
                        let can_change = !shown || visible.len() > 1;
                        let target_group = setting_group_for_tab(tab);

                        ui.push_id(("bag-page", tab), |ui| {
                            let (card_rect, card_hover_resp) =
                                ui.allocate_exact_size(Vec2::new(card_w, card_h), Sense::hover());
                            let bg_slot = ui.painter().add(egui::Shape::Noop);
                            let stroke_slot = ui.painter().add(egui::Shape::Noop);

                            let cy = card_rect.center().y;
                            let mut cursor_r = card_rect.right() - 9.0;

                            // 1. 右侧松绿开关
                            let sw_w = 40.0_f32;
                            let sw_rect = Rect::from_min_max(
                                Pos2::new(cursor_r - sw_w, cy - 13.0),
                                Pos2::new(cursor_r, cy + 13.0),
                            );
                            cursor_r = sw_rect.left() - 6.0;

                            // 2. 详情设置微链接（仅关联配置页的工具展示）
                            let gear_rect = target_group.map(|_| {
                                let w = 32.0_f32;
                                let r = Rect::from_min_max(
                                    Pos2::new(cursor_r - w, cy - 11.0),
                                    Pos2::new(cursor_r, cy + 11.0),
                                );
                                cursor_r = r.left() - 4.0;
                                r
                            });

                            // 3. 排序箭头（仅启用时展示，关闭态不留空白占位）
                            let arrow_rects = index.map(|_| {
                                let w = 18.0_f32;
                                let next_r = Rect::from_min_max(
                                    Pos2::new(cursor_r - w, cy - 11.0),
                                    Pos2::new(cursor_r, cy + 11.0),
                                );
                                cursor_r = next_r.left() - 2.0;
                                let prev_r = Rect::from_min_max(
                                    Pos2::new(cursor_r - w, cy - 11.0),
                                    Pos2::new(cursor_r, cy + 11.0),
                                );
                                cursor_r = prev_r.left() - 4.0;
                                (prev_r, next_r)
                            });

                            // 左侧可拖拽区域（启用卡片支持直接拖放重排）
                            let drag_rect = Rect::from_min_max(
                                Pos2::new(card_rect.left() + 2.0, card_rect.top() + 2.0),
                                Pos2::new(cursor_r.max(card_rect.left() + 36.0), card_rect.bottom() - 2.0),
                            );
                            let drag_resp = ui.interact(
                                drag_rect,
                                ui.id().with("drag"),
                                if shown { Sense::drag() } else { Sense::hover() },
                            );
                            let drag_resp = if shown {
                                drag_resp.dnd_set_drag_payload(PageDrag(tab));
                                drag_resp.on_hover_cursor(CursorIcon::Grab)
                            } else {
                                drag_resp
                            };

                            let dnd_target = index.is_some_and(|idx| {
                                card_hover_resp
                                    .dnd_hover_payload::<PageDrag>()
                                    .or_else(|| drag_resp.dnd_hover_payload::<PageDrag>())
                                    .is_some_and(|payload| {
                                        visible
                                            .iter()
                                            .position(|item| *item == payload.0)
                                            .is_some_and(|from| from != idx)
                                    })
                            });
                            if let Some(idx) = index {
                                if let Some(payload) = card_hover_resp
                                    .dnd_release_payload::<PageDrag>()
                                    .or_else(|| drag_resp.dnd_release_payload::<PageDrag>())
                                {
                                    reordered = Some((payload.0, idx));
                                }
                            }

                            // 交互：开关
                            let tab_lbl = paw_tab_label(loc, tab);
                            let sw_id = ui.id().with("visible_sw");
                            let mut next_shown = shown;
                            let sw_toggled = ui
                                .add_enabled_ui(can_change, |ui| {
                                    let sw_resp = ui.interact(sw_rect, sw_id, Sense::click());
                                    switch_response(
                                        ui,
                                        sw_resp,
                                        sw_rect.center(),
                                        sw_id,
                                        tab_lbl,
                                        &mut next_shown,
                                        pal.caramel,
                                        pal,
                                    )
                                })
                                .inner;
                            if sw_toggled {
                                toggle = Some((tab, next_shown));
                            }

                            // 交互：设置微链接
                            let mut gear_hovered = false;
                            if let (Some(group), Some(gr)) = (target_group, gear_rect) {
                                let gr_resp = ui
                                    .interact(gr, ui.id().with("cfg"), Sense::click())
                                    .on_hover_cursor(CursorIcon::PointingHand);
                                gr_resp.widget_info(|| {
                                    egui::WidgetInfo::labeled(
                                        egui::WidgetType::Button,
                                        true,
                                        if loc.is_english() {
                                            format!("{tab_lbl} settings")
                                        } else {
                                            format!("{tab_lbl} 设置")
                                        },
                                    )
                                });
                                gear_hovered = gr_resp.hovered() || gr_resp.has_focus();
                                if gear_hovered {
                                    ui.painter().rect_filled(gr, 5.5, pal.caramel_soft);
                                }
                                let fg = if gear_hovered { pal.caramel } else { pal.muted };
                                let g = ui.painter().layout_no_wrap(
                                    l_loc(loc, "设置", "Edit").to_owned(),
                                    sfont_w(TypeRole::Caption, Weight::Medium),
                                    fg,
                                );
                                paint_crisp_galley(
                                    ui.painter(),
                                    gr.center() - g.size() * 0.5,
                                    g,
                                    fg,
                                );
                                if gr_resp.clicked() {
                                    destination = Some(group);
                                }
                            }

                            // 交互：自定义矢量排序箭头 ‹ / ›
                            let mut arrow_hovered = false;
                            if let (Some(idx), Some((prev_r, next_r))) = (index, arrow_rects) {
                                let paint_mini_arrow = |ui: &mut egui::Ui,
                                                        r: Rect,
                                                        id_tag: &str,
                                                        enabled: bool,
                                                        dir_left: bool,
                                                        label: String|
                                 -> (bool, bool) {
                                    let resp = ui.interact(
                                        r,
                                        ui.id().with(id_tag),
                                        if enabled { Sense::click() } else { Sense::hover() },
                                    );
                                    let resp = if enabled {
                                        resp.on_hover_cursor(CursorIcon::PointingHand)
                                    } else {
                                        resp
                                    };
                                    resp.widget_info(|| {
                                        egui::WidgetInfo::labeled(
                                            egui::WidgetType::Button,
                                            enabled,
                                            label.clone(),
                                        )
                                    });
                                    let hov = enabled && (resp.hovered() || resp.has_focus());
                                    if hov {
                                        ui.painter().rect_filled(r, 5.0, pal.control_hover);
                                    }
                                    let stroke_col = if !enabled {
                                        mix_rgb(pal.card_bg, pal.muted, 0.34)
                                    } else if hov {
                                        pal.caramel
                                    } else {
                                        pal.muted
                                    };
                                    let c = r.center();
                                    let dx = if dir_left { -2.2 } else { 2.2 };
                                    let pts = vec![
                                        Pos2::new(c.x - dx, c.y - 3.6),
                                        Pos2::new(c.x + dx, c.y),
                                        Pos2::new(c.x - dx, c.y + 3.6),
                                    ];
                                    ui.painter().add(egui::Shape::line(
                                        pts,
                                        Stroke::new(1.4_f32, stroke_col),
                                    ));
                                    (enabled && resp.clicked(), hov)
                                };

                                let (p_clk, p_hov) = paint_mini_arrow(
                                    ui,
                                    prev_r,
                                    "prev",
                                    idx > 0,
                                    true,
                                    if loc.is_english() {
                                        format!("Move {tab_lbl} earlier")
                                    } else {
                                        format!("前移 {tab_lbl}")
                                    },
                                );
                                if p_clk {
                                    reordered = Some((tab, idx - 1));
                                }
                                let (n_clk, n_hov) = paint_mini_arrow(
                                    ui,
                                    next_r,
                                    "next",
                                    idx + 1 < visible.len(),
                                    false,
                                    if loc.is_english() {
                                        format!("Move {tab_lbl} later")
                                    } else {
                                        format!("后移 {tab_lbl}")
                                    },
                                );
                                if n_clk {
                                    reordered = Some((tab, idx + 1));
                                }
                                arrow_hovered = p_hov || n_hov;
                            }

                            let hovered = card_hover_resp.hovered()
                                || drag_resp.hovered()
                                || gear_hovered
                                || arrow_hovered;
                            let card_bg = if shown {
                                if hovered {
                                    mix_rgb(pal.card_bg, pal.caramel, 0.04)
                                } else {
                                    pal.card_bg
                                }
                            } else if hovered {
                                pal.control_bg
                            } else {
                                pal.subtle_bg
                            };
                            let card_stroke = if dnd_target {
                                Stroke::new(2.0_f32, pal.caramel)
                            } else if shown {
                                Stroke::new(
                                    1.0_f32,
                                    mix_rgb(
                                        pal.border,
                                        pal.caramel,
                                        if pal.dark { 0.34 } else { 0.28 },
                                    ),
                                )
                            } else {
                                Stroke::new(1.0_f32, pal.divider)
                            };
                            ui.painter().set(
                                bg_slot,
                                egui::epaint::RectShape::filled(card_rect, 10.0, card_bg),
                            );
                            ui.painter().set(
                                stroke_slot,
                                egui::epaint::RectShape::stroke(
                                    card_rect,
                                    10.0,
                                    card_stroke,
                                    StrokeKind::Inside,
                                ),
                            );

                            // 左侧：柔和色调图标徽章 + 标题 + 默认/序号标记
                            let icon_r = Rect::from_min_size(
                                Pos2::new(card_rect.left() + 9.0, cy - 13.0),
                                Vec2::splat(26.0),
                            );
                            let (icon_fg, icon_bg) = tab_icon_tint(tab);
                            ui.painter().rect_filled(
                                icon_r,
                                7.0,
                                if shown { icon_bg } else { pal.control_bg },
                            );
                            paint_tab_vector_icon(
                                ui.painter(),
                                tab,
                                icon_r.center(),
                                13.5,
                                if shown { icon_fg } else { pal.muted },
                            );

                            let title_left = icon_r.right() + 8.0;
                            let title_avail = (cursor_r - title_left - 2.0).max(20.0);
                            let title_col = if shown { pal.text } else { pal.muted };
                            let raw_title = ui.painter().layout_no_wrap(
                                tab_lbl.to_owned(),
                                sfont_w(
                                    TypeRole::Callout,
                                    if shown { Weight::Medium } else { Weight::Regular },
                                ),
                                title_col,
                            );
                            let default_badge_w = if loc.is_english() { 34.0 } else { 26.0 };
                            let default_badge_reserve = default_badge_w + 4.0;
                            let show_default_badge =
                                is_default && raw_title.size().x + default_badge_reserve <= title_avail;
                            let show_order_tag = !show_default_badge
                                && index.is_some()
                                && raw_title.size().x + 22.0 <= title_avail;
                            let max_title_w = if show_default_badge {
                                (title_avail - default_badge_reserve).max(20.0)
                            } else if show_order_tag {
                                (title_avail - 22.0).max(20.0)
                            } else {
                                title_avail
                            };
                            let title_g = if raw_title.size().x <= max_title_w {
                                raw_title
                            } else {
                                layout_ellipsized_line(
                                    ui.painter(),
                                    tab_lbl,
                                    sfont_w(
                                        TypeRole::Callout,
                                        if shown { Weight::Medium } else { Weight::Regular },
                                    ),
                                    title_col,
                                    max_title_w,
                                )
                            };
                            let title_w = title_g.size().x;
                            let clip = ui.painter().clip_rect().intersect(card_rect.shrink(1.0));
                            let cp = ui.painter().with_clip_rect(clip);
                            paint_crisp_galley(
                                &cp,
                                Pos2::new(title_left, cy - title_g.size().y * 0.5),
                                title_g,
                                title_col,
                            );

                            if show_default_badge {
                                let pill_r = Rect::from_min_size(
                                    Pos2::new(title_left + title_w + 5.0, cy - 8.5),
                                    Vec2::new(default_badge_w, 17.0),
                                );
                                cp.rect_filled(pill_r, 5.0, pal.caramel_soft);
                                let dg = cp.layout_no_wrap(
                                    l_loc(loc, "默认", "Main").to_owned(),
                                    sfont_w(TypeRole::Axis, Weight::Medium),
                                    pal.caramel,
                                );
                                paint_crisp_galley(
                                    &cp,
                                    pill_r.center() - dg.size() * 0.5,
                                    dg,
                                    pal.caramel,
                                );
                            } else if show_order_tag {
                                if let Some(idx) = index {
                                    let og = cp.layout_no_wrap(
                                        format!("#{}", idx + 1),
                                        sfont(TypeRole::Axis),
                                        pal.muted,
                                    );
                                    paint_crisp_galley(
                                        &cp,
                                        Pos2::new(title_left + title_w + 5.0, cy - og.size().y * 0.5),
                                        og,
                                        pal.muted,
                                    );
                                }
                            }
                        });
                    }
                });
            }

            if visible.len() == 1 {
                ui.label(
                    egui::RichText::new(l_loc(
                        loc,
                        "至少保留一个工具页。",
                        "Keep at least one tool tab visible.",
                    ))
                    .font(sfont(TypeRole::Footnote))
                    .color(pal.muted),
                );
            }
            if let Some((tab, to)) = reordered {
                if let Some(from) = visible.iter().position(|item| *item == tab) {
                    visible.remove(from);
                    visible.insert(to.min(visible.len()), tab);
                }
            }
            if let Some((tab, shown)) = toggle {
                if shown && !visible.contains(&tab) {
                    visible.push(tab);
                } else if !shown && visible.len() > 1 {
                    visible.retain(|item| *item != tab);
                }
            }
            if visible != settings.effective_paw_enabled_tabs() {
                settings.paw_enabled_tabs = visible.clone();
                settings.sanitize();
                flags
                    .extra_commands
                    .push(StageCommand::ApplyPawTabPreset(visible));
                flags.settings_changed = true;
            }
        });
        if let Some(group) = destination {
            self.open_setting_detail(group, None);
            ui.ctx().request_repaint();
        }
    }

    #[allow(dead_code)]
    pub(in crate::ui::settings_view) fn card_paw_pages(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        settings: &mut Settings,
        flags: &mut SettingsSyncFlags,
    ) {
        let loc = active_locale(ui.ctx());
        settings_card(ui, pal, l_loc(loc, "在百宝袋显示", "Visible Paw Bag Tabs"), None, |ui| {
            self.body_paw_pages(ui, pal, settings, flags);
        });
    }
}
