//! 一级页面：舒展 4 列柔彩网格启动器（仅展示实际已安装的小工具，空位自然留白，绝不渲染「预留」占位）。

use super::super::assistant_tabs::fit_single_line_galley;
use super::super::*;
use super::ios_ui::{
    ios_divider_color, ios_group_fill, own_panel_wheel_in_rect, paint_ios_group_card,
    toolbox_action_chip, IOS_BADGE_RED, IOS_BLUE, IOS_GREEN,
};
use super::registry::{self, LauncherBadge};
use super::ToolboxUiState;
use crate::assist::toolbox_data::ToolboxTool;
use crate::ui::theme::{tfont_w, Surface, TypeRole, Weight};

/// 一级页面：4 列宽裕柔彩卡片启动器（<=4 个工具居中单行，5..=8 个工具 2×4 网格，空位自然留白，9+ 自动纵向滚动）。
pub(super) fn render_toolbox_launcher(
    state: &mut ToolboxUiState,
    ui: &mut egui::Ui,
    body: &PawPanelBodyData<'_>,
    _accent: Color32,
    skin: &DesktopSkinPalette,
    s: f32,
) {
    let installed = ToolboxTool::installed_tools(&body.settings.disabled_plugins);
    let avail_w = ui.available_width().max(220.0 * s);
    let avail_h = ui.available_height().clamp(88.0 * s, 124.0 * s);

    if installed.is_empty() {
        ui.allocate_ui_with_layout(
            Vec2::new(avail_w, avail_h),
            egui::Layout::top_down(egui::Align::Center),
            |ui| {
                let card_h = (avail_h - 14.0 * s).clamp(68.0 * s, 84.0 * s);
                ui.add_space(((avail_h - card_h) * 0.5).max(4.0 * s));
                let (card_r, _) =
                    ui.allocate_exact_size(Vec2::new(avail_w, card_h), Sense::hover());
                paint_ios_group_card(ui.painter(), card_r, 14.0 * s, skin, s);
                ui.allocate_new_ui(
                    egui::UiBuilder::new()
                        .max_rect(card_r)
                        .layout(egui::Layout::top_down(egui::Align::Center)),
                    |ui| {
                        ui.add_space(((card_h - 42.0 * s) * 0.5).max(6.0 * s));
                        let g = ui.painter().layout_no_wrap(
                            "还没有已安装的小工具插件".to_string(),
                            tfont_w(Surface::Panel, TypeRole::Footnote, Weight::Medium, s),
                            skin.text_secondary,
                        );
                        let (r, _) = ui.allocate_exact_size(g.size(), Sense::hover());
                        paint_crisp_galley(ui.painter(), r.min, g, skin.text_secondary);
                        ui.add_space(7.0 * s);
                        if toolbox_action_chip(ui, "+ 安装小工具插件", true, IOS_BLUE, skin, s)
                            .clicked()
                        {
                            state.open_plugin_manager();
                        }
                    },
                );
            },
        );
        return;
    }

    let mut clicked_tool: Option<ToolboxTool> = None;

    let cols = 4usize;
    let total_cells = installed.len();
    let rows = total_cells.div_ceil(cols);
    let card_h = (avail_h - 1.0 * s).max(86.0 * s);
    let (card_r, _) = ui.allocate_exact_size(Vec2::new(avail_w, card_h), Sense::hover());
    paint_ios_group_card(ui.painter(), card_r, 14.0 * s, skin, s);

    let cell_w = card_r.width() / cols as f32;
    let cell_h = if rows == 1 {
        card_r.height()
    } else if rows == 2 {
        card_r.height() / 2.0
    } else {
        (card_r.height() / 2.0).max(46.0 * s)
    };
    let icon_sz = if rows == 1 {
        (32.0 * s).min(cell_h - 26.0 * s).max(24.0 * s)
    } else {
        (28.0 * s).min(cell_h - 19.0 * s).max(22.0 * s)
    };

    let render_cell = |ui: &mut egui::Ui, cell_r: Rect, tool: ToolboxTool| -> Option<ToolboxTool> {
        let module = registry::handler(tool);
        let label_gap = if rows == 1 { 5.0 * s } else { 3.0 * s };
        let content_h = icon_sz + label_gap + 12.0 * s;
        let top_y = cell_r.top() + ((cell_r.height() - content_h) * 0.5).max(3.0 * s);
        let label_cy = top_y + icon_sz + label_gap + 5.5 * s;

        let resp = ui
            .interact(
                cell_r,
                ui.id().with(("paw_tb_cell", tool.plugin_id())),
                Sense::click(),
            )
            .on_hover_cursor(CursorIcon::PointingHand);
        resp.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::Button, true, tool.full_name())
        });
        let hov = resp.hovered();
        let pressed = resp.is_pointer_button_down_on();
        if hov || pressed {
            ui.painter()
                .rect_filled(cell_r.shrink(4.0 * s), 10.0 * s, skin.hover_fill);
        }

        let lift = if pressed {
            0.5 * s
        } else if hov {
            -s
        } else {
            0.0
        };
        let draw_sz = if pressed { icon_sz * 0.94 } else { icon_sz };
        let icon_r = Rect::from_center_size(
            Pos2::new(cell_r.center().x, top_y + icon_sz * 0.5 + lift),
            Vec2::splat(draw_sz),
        );
        module.paint_app_icon(ui.painter(), icon_r, skin, hov, false, s);

        // 运行中 / 限幅 / 便签计数角标轻贴图标右上角
        match module.launcher_badge(state, body.settings) {
            LauncherBadge::None => {}
            LauncherBadge::Dot(dot_col) => {
                let dot_r = 2.5 * s;
                let badge_c = Pos2::new(icon_r.right() - 1.0 * s, icon_r.top() + 1.0 * s);
                ui.painter()
                    .circle_filled(badge_c, dot_r + 1.15 * s, ios_group_fill(skin));
                ui.painter().circle_filled(badge_c, dot_r, dot_col);
            }
            LauncherBadge::Count(count) if count > 0 => {
                let cnt_txt = if count > 99 {
                    "99+".to_string()
                } else {
                    count.to_string()
                };
                let g_cnt = ui.painter().layout_no_wrap(
                    cnt_txt,
                    tfont_w(Surface::Panel, TypeRole::Caption, Weight::Bold, s * 0.76),
                    Color32::WHITE,
                );
                let pill_h = 10.2 * s;
                let pill_w = (g_cnt.size().x + 4.4 * s).max(pill_h);
                let pill_r = Rect::from_center_size(
                    Pos2::new(icon_r.right() - 0.5 * s, icon_r.top() + 1.0 * s),
                    Vec2::new(pill_w, pill_h),
                );
                ui.painter().rect_filled(
                    pill_r.expand(1.0 * s),
                    (pill_h + 2.0 * s) * 0.5,
                    ios_group_fill(skin),
                );
                ui.painter().rect_filled(pill_r, pill_h * 0.5, IOS_BADGE_RED);
                paint_crisp_galley(
                    ui.painter(),
                    pill_r.center() - g_cnt.mesh_bounds.center().to_vec2(),
                    g_cnt,
                    Color32::WHITE,
                );
            }
            LauncherBadge::Count(_) => {}
        }

        let live_caption = module.launcher_caption(state);
        let is_live_caption = live_caption.is_some();
        let caption = live_caption.unwrap_or_else(|| tool.label().to_string());
        let txt_col = if is_live_caption {
            ensure_contrast_over(IOS_GREEN, ios_group_fill(skin), 3.6)
        } else if hov {
            skin.text_primary
        } else {
            skin.text_secondary
        };
        let font = tfont_w(
            Surface::Panel,
            TypeRole::Caption,
            if hov || is_live_caption {
                Weight::Bold
            } else {
                Weight::Medium
            },
            s,
        );
        let g = fit_single_line_galley(
            ui.painter(),
            &caption,
            font,
            txt_col,
            (cell_r.width() - 8.0 * s).max(36.0 * s),
        );
        paint_crisp_galley(
            ui.painter(),
            Pos2::new(
                cell_r.center().x - g.size().x * 0.5,
                label_cy - g.mesh_bounds.center().y,
            ),
            g,
            txt_col,
        );

        resp.clicked().then_some(tool)
    };

    if rows <= 2 {
        let inset = 8.0 * s;
        let div_st = Stroke::new(0.75_f32, ios_divider_color(skin));
        if rows == 2 {
            let mid_y = card_r.top() + cell_h;
            ui.painter().line_segment(
                [
                    Pos2::new(card_r.left() + inset, mid_y),
                    Pos2::new(card_r.right() - inset, mid_y),
                ],
                div_st,
            );
        }
        for col in 1..cols {
            let x = card_r.left() + cell_w * col as f32;
            ui.painter().line_segment(
                [
                    Pos2::new(x, card_r.top() + inset),
                    Pos2::new(x, card_r.bottom() - inset),
                ],
                div_st,
            );
        }

        for (idx, &tool) in installed.iter().enumerate() {
            let row = idx / cols;
            let col = idx % cols;
            let cell_r = Rect::from_min_size(
                Pos2::new(
                    card_r.left() + col as f32 * cell_w,
                    card_r.top() + row as f32 * cell_h,
                ),
                Vec2::new(cell_w, cell_h),
            );
            if let Some(t) = render_cell(ui, cell_r, tool) {
                clicked_tool = Some(t);
            }
        }
    } else {
        own_panel_wheel_in_rect(ui, card_r);
        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(card_r), |ui| {
            egui::ScrollArea::vertical()
                .id_salt("paw_toolbox_app_grid")
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded)
                .max_height(card_r.height())
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    let div_st = Stroke::new(0.75_f32, ios_divider_color(skin));
                    for row in 0..rows {
                        let (row_r, _) = ui.allocate_exact_size(
                            Vec2::new(card_r.width(), cell_h),
                            Sense::hover(),
                        );
                        if row > 0 {
                            ui.painter().line_segment(
                                [
                                    Pos2::new(row_r.left() + 8.0 * s, row_r.top()),
                                    Pos2::new(row_r.right() - 8.0 * s, row_r.top()),
                                ],
                                div_st,
                            );
                        }
                        for col in 1..cols {
                            let x = row_r.left() + cell_w * col as f32;
                            ui.painter().line_segment(
                                [
                                    Pos2::new(x, row_r.top() + 6.0 * s),
                                    Pos2::new(x, row_r.bottom() - 6.0 * s),
                                ],
                                div_st,
                            );
                        }
                        for col in 0..cols {
                            let idx = row * cols + col;
                            let Some(&tool) = installed.get(idx) else {
                                break;
                            };
                            let cell_r = Rect::from_min_size(
                                Pos2::new(row_r.left() + col as f32 * cell_w, row_r.top()),
                                Vec2::new(cell_w, cell_h),
                            );
                            if let Some(t) = render_cell(ui, cell_r, tool) {
                                clicked_tool = Some(t);
                            }
                        }
                    }
                });
        });
    }

    if let Some(tool) = clicked_tool {
        state.open_tool(tool);
    }
}
