use super::super::{safe_clamp_f32, StageCommand};
use crate::ui::theme::{
    active_desktop_skin, active_drawer_scale, chip_button, ensure_contrast_over,
    paint_crisp_galley, paint_liquid_hairline, paint_treasure_bag_cushion, tfont, tfont_w,
    DesktopSkinPalette, PawBagIcon, PawCushionStyle, Surface, TypeRole, Weight,
};
use eframe::egui::{self, Color32, CursorIcon, Pos2, Sense, Stroke, StrokeKind, Vec2};

/// 先测量摆放右侧按钮，再在剩余左侧空间截断渲染文本，杜绝窄屏或大字号缩放下横行碰撞重叠。
pub(crate) fn split_row_right_first(
    ui: &mut egui::Ui,
    min_h: f32,
    add_left: impl FnOnce(&mut egui::Ui),
    add_right: impl FnOnce(&mut egui::Ui),
) {
    let s = active_drawer_scale(ui.ctx());
    crate::ui::theme::controls::split_row_layout(
        ui,
        min_h,
        40.0 * s,
        24.0 * s,
        false,
        add_left,
        add_right,
    );
}

/// 桌宠互动高对比磨砂动作磁贴：深浅壁纸下均具轻盈边框质感，激活态升起实体胶囊并点亮焦糖微光锚点。
pub(super) fn nest_action_tile_btn(
    ui: &mut egui::Ui,
    label: &str,
    selected: bool,
    size: Vec2,
    skin: &DesktopSkinPalette,
    s: f32,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::Button, ui.is_enabled(), selected, label)
    });
    if ui.is_rect_visible(rect) {
        let pressed = response.is_pointer_button_down_on();
        let hovered = response.hovered();
        let draw_r = if pressed { rect.shrink(0.45 * s) } else { rect };
        let radius = 8.8 * s;
        let painter = ui.painter();

        let fill = if selected {
            skin.selected_pill
        } else if pressed {
            crate::ui::theme::mix_rgb(skin.neutral_chip_hover, skin.text_primary, 0.08)
        } else if hovered {
            skin.neutral_chip_hover
        } else {
            skin.stage_card
        };

        if selected && !pressed {
            painter.rect_filled(
                draw_r.translate(Vec2::new(0.0, 1.0 * s)),
                radius,
                skin.selected_pill_shadow,
            );
        }

        painter.rect_filled(draw_r, radius, fill);

        if response.has_focus() || selected {
            let active_border =
                crate::ui::theme::mix_rgb(skin.selected_pill_border, skin.caramel, 0.45);
            painter.rect_stroke(
                draw_r,
                radius,
                Stroke::new((1.05 * s).max(1.0), active_border),
                StrokeKind::Inside,
            );
        } else if hovered {
            let hover_border = crate::ui::theme::mix_rgb(skin.stage_border, skin.caramel, 0.38);
            painter.rect_stroke(
                draw_r,
                radius,
                Stroke::new((0.95 * s).max(0.9), hover_border),
                StrokeKind::Inside,
            );
        } else {
            painter.rect_stroke(
                draw_r,
                radius,
                Stroke::new((0.85 * s).max(0.85), skin.stage_border),
                StrokeKind::Inside,
            );
        }

        let raw_ink = if selected || hovered {
            skin.text_primary
        } else {
            skin.text_secondary
        };
        let text = ensure_contrast_over(raw_ink, fill, 4.6);
        let weight = if selected {
            Weight::Medium
        } else {
            Weight::Regular
        };
        let galley = painter.layout_no_wrap(
            label.to_string(),
            tfont_w(Surface::Stage, TypeRole::Callout, weight, s),
            text,
        );
        paint_crisp_galley(
            painter,
            draw_r.center() - galley.mesh_bounds.center().to_vec2(),
            galley,
            text,
        );

        if selected {
            let dot_pos = Pos2::new(draw_r.right() - 5.2 * s, draw_r.top() + 5.2 * s);
            painter.circle_filled(
                dot_pos,
                3.1 * s,
                Color32::from_rgba_unmultiplied(
                    skin.caramel.r(),
                    skin.caramel.g(),
                    skin.caramel.b(),
                    68,
                ),
            );
            painter.circle_filled(dot_pos, 1.75 * s, skin.caramel);
        }
    }
    response.on_hover_cursor(CursorIcon::PointingHand)
}

/// 桌宠互动分区眉题：左侧焦糖微圆点 + 清晰中号字重标题 + 右侧柔和渐隐细线，利落分明。
pub(super) fn nest_section_eyebrow(ui: &mut egui::Ui, title: &str, skin: &DesktopSkinPalette, s: f32) {
    let w = ui.available_width().max(40.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, 14.5 * s), Sense::hover());
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let dot_center = Pos2::new(rect.left() + 3.2 * s, rect.center().y);
        painter.circle_filled(dot_center, 2.2 * s, skin.caramel);
        let g = painter.layout_no_wrap(
            title.to_string(),
            tfont(Surface::Stage, TypeRole::Caption, s),
            skin.text_secondary,
        );
        let label_x = rect.left() + 8.5 * s;
        paint_crisp_galley(
            painter,
            Pos2::new(label_x, rect.center().y - g.size().y * 0.5),
            g.clone(),
            skin.text_secondary,
        );
        let line_x0 = label_x + g.size().x + 7.5 * s;
        let line_x1 = rect.right() - 2.0 * s;
        if line_x1 > line_x0 + 8.0 * s {
            paint_liquid_hairline(painter, line_x0, line_x1, rect.center().y, skin, s);
        }
    }
}

/// 抽屉内轻量微胶囊按钮（全面替代简陋的 `ui.small_button`）。
pub(super) fn drawer_micro_btn(
    ui: &mut egui::Ui,
    label: &str,
    danger: bool,
    skin: &DesktopSkinPalette,
    s: f32,
) -> egui::Response {
    let fg = if danger {
        skin.coral
    } else {
        skin.text_secondary
    };
    let g = ui
        .painter()
        .layout_no_wrap(label.to_string(), tfont(Surface::Stage, TypeRole::Caption, s), fg);
    let h = 20.5 * s;
    let w = (g.size().x + 11.0 * s).max(20.5 * s);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, h), Sense::click());
    if ui.is_rect_visible(rect) {
        let hov = resp.hovered();
        let fill = if hov {
            if danger {
                skin.coral_soft
            } else {
                skin.neutral_chip_hover
            }
        } else {
            skin.neutral_chip
        };
        ui.painter().rect_filled(rect, h * 0.5, fill);
        if hov && danger {
            ui.painter().rect_stroke(
                rect,
                h * 0.5,
                Stroke::new(
                    (1.0 * s).max(1.0),
                    crate::ui::theme::mix_rgb(skin.coral_soft, skin.coral, 0.45),
                ),
                StrokeKind::Inside,
            );
        }
        let ink = if hov && !danger {
            skin.text_primary
        } else {
            fg
        };
        paint_crisp_galley(ui.painter(), rect.center() - g.size() * 0.5, g, ink);
    }
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

/// 抽屉内圆角勾选圆点（替代原生方框 `ui.checkbox`）。
pub(super) fn drawer_check_circle(
    ui: &mut egui::Ui,
    checked: &mut bool,
    skin: &DesktopSkinPalette,
    s: f32,
) -> bool {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(18.0 * s), Sense::click());
    let mut toggled = false;
    if resp.clicked() {
        *checked = !*checked;
        toggled = true;
    }
    if ui.is_rect_visible(rect) {
        let r = 7.2 * s;
        let c = rect.center();
        if *checked {
            ui.painter().circle_filled(c, r, skin.sage);
            let st = Stroke::new(1.5 * s, Color32::WHITE);
            ui.painter().line_segment(
                [
                    c + Vec2::new(-3.0 * s, 0.2 * s),
                    c + Vec2::new(-0.8 * s, 2.4 * s),
                ],
                st,
            );
            ui.painter().line_segment(
                [
                    c + Vec2::new(-0.8 * s, 2.4 * s),
                    c + Vec2::new(3.2 * s, -2.2 * s),
                ],
                st,
            );
        } else {
            ui.painter().circle_filled(c, r, skin.stage_card);
            ui.painter().circle_stroke(
                c,
                r,
                Stroke::new(
                    1.1 * s,
                    if resp.hovered() {
                        skin.caramel
                    } else {
                        skin.text_muted
                    },
                ),
            );
        }
    }
    resp.on_hover_cursor(CursorIcon::PointingHand);
    toggled
}

/// 绘制平滑 8 齿渐开线斜切轮廓齿轮 + 清晰中心轴孔（与百宝袋顶栏齿轮保持一致的工业矢量精度）。
fn paint_drawer_gear_icon(painter: &egui::Painter, center: Pos2, size: f32, color: Color32) {
    let r_tip = size * 0.455;
    let r_root = size * 0.345;
    let r_bore = size * 0.155;
    let sw = safe_clamp_f32(size * 0.088, 0.95, 1.32);
    let teeth = 8usize;
    let step = std::f32::consts::TAU / teeth as f32;
    let mut contour = Vec::with_capacity(teeth * 6);
    for i in 0..teeth {
        let base = i as f32 * step;
        for &(da, rad) in &[
            (-0.27_f32, r_root),
            (-0.185, r_root),
            (-0.115, r_tip),
            (0.115, r_tip),
            (0.185, r_root),
            (0.27, r_root),
        ] {
            let a = base + da;
            contour.push(center + Vec2::new(rad * a.cos(), rad * a.sin()));
        }
    }
    painter.add(egui::Shape::closed_line(contour, Stroke::new(sw, color)));
    painter.circle_stroke(center, r_bore, Stroke::new((sw * 0.96).max(0.92), color));
}

/// 抽屉顶栏设置齿轮圆形按钮：内嵌 8 齿渐开线矢量齿轮。
fn drawer_gear_circle_btn(
    ui: &mut egui::Ui,
    skin: &DesktopSkinPalette,
    s: f32,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(20.5 * s), Sense::click());
    resp.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), "设置")
    });
    if ui.is_rect_visible(rect) {
        let hov = resp.hovered();
        let pressed = resp.is_pointer_button_down_on();
        let k = if pressed { 0.92 } else { 1.0 };
        let sk = s * k;
        let c = rect.center();
        let bg = if hov {
            skin.neutral_chip_hover
        } else {
            skin.stage_card
        };
        let bd = if hov {
            crate::ui::theme::mix_rgb(skin.stage_border, skin.text_secondary, 0.35)
        } else {
            skin.stage_border
        };
        let fg = if hov {
            skin.text_primary
        } else {
            skin.text_secondary
        };
        ui.painter().circle_filled(c, 9.4 * s, bg);
        ui.painter()
            .circle_stroke(c, 9.4 * s, Stroke::new(0.8 * s, bd));
        paint_drawer_gear_icon(ui.painter(), c, 11.8 * sk, fg);
        // 保留透明布局节点以兼容无头测试按符号定位按钮
        let g = ui.painter().layout_no_wrap(
            "⚙".to_string(),
            tfont(Surface::Stage, TypeRole::Caption, s),
            Color32::TRANSPARENT,
        );
        paint_crisp_galley(
            ui.painter(),
            c - g.mesh_bounds.center().to_vec2(),
            g,
            Color32::TRANSPARENT,
        );
    }
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn drawer_header(
    ui: &mut egui::Ui,
    title: &str,
    paw_style: &PawCushionStyle,
    paw_orb_toggles_panel: bool,
    reduce_motion: bool,
    settings_command: StageCommand,
    settings_label: Option<&str>,
    show_close_btn: bool,
    commands: &mut Vec<StageCommand>,
    close_drawer: &mut bool,
) {
    let s = active_drawer_scale(ui.ctx());
    let skin = active_desktop_skin(ui.ctx());
    let f_title = tfont(Surface::Stage, TypeRole::Title2, s);
    let mut toggle_paw_panel = false;
    let mut open_settings = false;
    let mut close_clicked = false;
    split_row_right_first(
        ui,
        24.0 * s,
        |ui| {
            ui.spacing_mut().item_spacing.x = 6.5 * s;
            let sense = if paw_orb_toggles_panel {
                Sense::click()
            } else {
                Sense::hover()
            };
            let (r, orb_resp) = ui.allocate_exact_size(Vec2::splat(21.0 * s), sense);
            let hov_t = if paw_orb_toggles_panel {
                orb_resp.widget_info(|| {
                    egui::WidgetInfo::labeled(
                        egui::WidgetType::Button,
                        ui.is_enabled(),
                        "百宝袋",
                    )
                });
                ui.ctx().animate_bool_with_time(
                    ui.id().with("drawer_hdr_paw_orb_hv"),
                    orb_resp.hovered(),
                    if reduce_motion { 0.0 } else { 0.14 },
                )
            } else {
                0.0
            };
            if ui.is_rect_visible(r) {
                paint_treasure_bag_cushion(
                    ui.painter(),
                    r.center(),
                    19.5 * s,
                    paw_style,
                    hov_t,
                    false,
                    1.0,
                    PawBagIcon::Paw,
                    false,
                );
            }
            if paw_orb_toggles_panel
                && orb_resp
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .clicked()
            {
                toggle_paw_panel = true;
            }
            ui.add(
                egui::Label::new(
                    egui::RichText::new(title)
                        .font(f_title)
                        .color(skin.text_primary),
                )
                .truncate(),
            );
        },
        |ui| {
            ui.spacing_mut().item_spacing.x = 5.0 * s;
            if show_close_btn {
                let (close_r, close_resp) =
                    ui.allocate_exact_size(Vec2::splat(20.5 * s), Sense::click());
                if ui.is_rect_visible(close_r) {
                    let hov = close_resp.hovered();
                    let bg = if hov { skin.coral_soft } else { skin.stage_card };
                    let bd = if hov {
                        Color32::from_rgba_unmultiplied(
                            skin.coral.r(),
                            skin.coral.g(),
                            skin.coral.b(),
                            120,
                        )
                    } else {
                        skin.stage_border
                    };
                    let fg = if hov {
                        skin.coral
                    } else {
                        skin.text_secondary
                    };
                    ui.painter().circle_filled(close_r.center(), 9.4 * s, bg);
                    ui.painter()
                        .circle_stroke(close_r.center(), 9.4 * s, Stroke::new(0.8 * s, bd));
                    let d = 2.9 * s;
                    let c = close_r.center();
                    ui.painter().line_segment(
                        [c - Vec2::splat(d), c + Vec2::splat(d)],
                        Stroke::new(1.4 * s, fg),
                    );
                    ui.painter().line_segment(
                        [Pos2::new(c.x - d, c.y + d), Pos2::new(c.x + d, c.y - d)],
                        Stroke::new(1.4 * s, fg),
                    );
                }
                if close_resp
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .clicked()
                {
                    close_clicked = true;
                }
            }
            let settings = if let Some(label) = settings_label {
                chip_button(ui, label, false)
            } else {
                drawer_gear_circle_btn(ui, &skin, s)
            };
            if settings.clicked() {
                open_settings = true;
            }
        },
    );
    if toggle_paw_panel {
        commands.push(StageCommand::TogglePawPanel);
        *close_drawer = true;
    } else if open_settings {
        commands.push(settings_command);
        *close_drawer = true;
    } else if close_clicked {
        *close_drawer = true;
    }
    ui.add_space(3.0 * s);
}
