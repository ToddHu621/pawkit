//! 二级页面：极简双列小工具插件管理（零描述文案，纯图标 + 名称 + 滑动拨动开关）。

use super::super::assistant_tabs::fit_single_line_galley;
use super::super::*;
use super::icons::paint_toolbox_app_icon;
use super::ios_ui::{
    ios_divider_color, ios_mini_switch, own_panel_wheel_in_rect, paint_ios_group_card, IOS_GREEN,
};
use crate::assist::toolbox_data::ToolboxTool;
use crate::ui::theme::{tfont_w, Surface, TypeRole, Weight};

/// 二级页面：清爽 2 列 × 3 行内嵌分组插件管理卡片（无描述冗余，直接通过 iOS 滑动开关启用/关闭）。
pub(super) fn render_toolbox_manage_plugins(
    ui: &mut egui::Ui,
    body: &PawPanelBodyData<'_>,
    _accent: Color32,
    skin: &DesktopSkinPalette,
    s: f32,
    out: &mut PawFrameOutput,
) {
    let list_h = ui.available_height().clamp(88.0 * s, 124.0 * s);
    let avail_w = ui.available_width().max(220.0 * s);
    let (card_r, _) = ui.allocate_exact_size(Vec2::new(avail_w, list_h), Sense::hover());
    own_panel_wheel_in_rect(ui, card_r);
    paint_ios_group_card(ui.painter(), card_r, 12.0 * s, skin, s);

    let tools = ToolboxTool::ALL;
    let total = tools.len();
    let cols = 2usize;
    let rows = total.div_ceil(cols);
    let mut toggle_cmd: Option<(String, bool)> = None;

    let render_cell = |ui: &mut egui::Ui, cell_r: Rect, tool: ToolboxTool| -> Option<(String, bool)> {
        let installed = tool.is_installed(&body.settings.disabled_plugins);
        let cell_in = cell_r.shrink2(Vec2::new(10.0 * s, 0.0));
        let mut toggled = false;
        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(cell_in), |ui| {
            split_row(
                ui,
                cell_in.height(),
                |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0 * s;
                    let (icon_r, _) =
                        ui.allocate_exact_size(Vec2::splat(20.0 * s), Sense::hover());
                    paint_toolbox_app_icon(
                        ui.painter(),
                        icon_r,
                        tool,
                        skin,
                        false,
                        !installed,
                        s,
                    );
                    let name_col = if installed {
                        skin.text_primary
                    } else {
                        skin.text_secondary
                    };
                    let max_name_w = (ui.available_width() - 4.0 * s).max(40.0 * s);
                    let name_g = fit_single_line_galley(
                        ui.painter(),
                        tool.full_name(),
                        tfont_w(Surface::Panel, TypeRole::Footnote, Weight::Bold, s),
                        name_col,
                        max_name_w,
                    );
                    let (tr, _) = ui.allocate_exact_size(
                        Vec2::new(name_g.size().x, cell_in.height()),
                        Sense::hover(),
                    );
                    paint_crisp_galley(
                        ui.painter(),
                        Pos2::new(tr.left(), tr.center().y - name_g.mesh_bounds.center().y),
                        name_g,
                        name_col,
                    );
                },
                |ui| {
                    if ios_mini_switch(
                        ui,
                        ("paw_tb_plugin_sw", tool.plugin_id()),
                        installed,
                        IOS_GREEN,
                        tool.full_name(),
                        skin,
                        s,
                    )
                    .clicked()
                    {
                        toggled = true;
                    }
                },
            );
        });
        toggled.then(|| (tool.plugin_id().to_string(), !installed))
    };

    if rows <= 3 {
        let cell_w = card_r.width() / cols as f32;
        let cell_h = card_r.height() / rows.max(1) as f32;
        let div_st = Stroke::new(0.75_f32, ios_divider_color(skin));

        // 中央垂直极细分隔线
        let mid_x = card_r.center().x;
        ui.painter().line_segment(
            [
                Pos2::new(mid_x, card_r.top() + 8.0 * s),
                Pos2::new(mid_x, card_r.bottom() - 8.0 * s),
            ],
            div_st,
        );

        // 行间水平内缩分隔线
        for row in 1..rows {
            let y = card_r.top() + cell_h * row as f32;
            ui.painter().line_segment(
                [
                    Pos2::new(card_r.left() + 10.0 * s, y),
                    Pos2::new(card_r.right() - 10.0 * s, y),
                ],
                div_st,
            );
        }

        for (idx, &tool) in tools.iter().enumerate() {
            let row = idx / cols;
            let col = idx % cols;
            let cell_r = Rect::from_min_size(
                Pos2::new(
                    card_r.left() + col as f32 * cell_w,
                    card_r.top() + row as f32 * cell_h,
                ),
                Vec2::new(cell_w, cell_h),
            );
            if let Some(cmd) = render_cell(ui, cell_r, tool) {
                toggle_cmd = Some(cmd);
            }
        }
    } else {
        let cell_w = card_r.width() / cols as f32;
        let cell_h = (card_r.height() / 3.0).max(30.0 * s);
        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(card_r), |ui| {
            egui::ScrollArea::vertical()
                .id_salt("paw_toolbox_plugin_manager_list")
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
                                    Pos2::new(row_r.left() + 10.0 * s, row_r.top()),
                                    Pos2::new(row_r.right() - 10.0 * s, row_r.top()),
                                ],
                                div_st,
                            );
                        }
                        let mid_x = row_r.center().x;
                        ui.painter().line_segment(
                            [
                                Pos2::new(mid_x, row_r.top() + 5.0 * s),
                                Pos2::new(mid_x, row_r.bottom() - 5.0 * s),
                            ],
                            div_st,
                        );
                        for col in 0..cols {
                            let idx = row * cols + col;
                            let Some(&tool) = tools.get(idx) else {
                                break;
                            };
                            let cell_r = Rect::from_min_size(
                                Pos2::new(row_r.left() + col as f32 * cell_w, row_r.top()),
                                Vec2::new(cell_w, cell_h),
                            );
                            if let Some(cmd) = render_cell(ui, cell_r, tool) {
                                toggle_cmd = Some(cmd);
                            }
                        }
                    }
                });
        });
    }

    if let Some((plugin_id, enabled)) = toggle_cmd {
        out.commands
            .push(StageCommand::SetPluginEnabled { plugin_id, enabled });
    }
}
