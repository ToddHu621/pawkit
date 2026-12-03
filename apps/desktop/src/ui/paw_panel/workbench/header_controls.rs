//! 百宝袋顶栏右侧控件：设置齿轮、插件管理拼图按钮、刷新与动作胶囊。

use super::super::*;
use std::f32::consts::TAU;

/// 绘制平滑 8 齿渐开线斜切轮廓齿轮 + 清晰中心轴孔（简洁工业轮廓，告别带刺放射线）。
pub(crate) fn paint_header_gear_icon(
    painter: &egui::Painter,
    center: Pos2,
    size: f32,
    color: Color32,
) {
    let r_tip = size * 0.455;
    let r_root = size * 0.345;
    let r_bore = size * 0.155;
    let sw = (size * 0.088).clamp(0.95, 1.28);
    let teeth = 8usize;
    let step = TAU / teeth as f32;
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

pub(super) fn header_gear_at(
    ui: &mut egui::Ui,
    rect: Rect,
    s: f32,
    skin: &DesktopSkinPalette,
) -> egui::Response {
    let resp = ui.interact(rect, ui.id().with("peeko_hdr_gear_btn"), Sense::click());
    resp.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), "设置")
    });
    if ui.is_rect_visible(rect) {
        let hovered = resp.hovered();
        let pressed = resp.is_pointer_button_down_on();
        let k = if pressed { 0.90 } else { 1.0 };
        let sk = s * k;
        let c = rect.center();
        if hovered || pressed {
            if skin.is_liquid_glass {
                let orb_r = Rect::from_center_size(c, Vec2::splat(19.0 * sk));
                crate::ui::theme::paint_ios26_glass_droplet(
                    ui.painter(),
                    orb_r,
                    orb_r.height() * 0.5,
                    if hovered { 1.0 } else { 0.0 },
                    if pressed { 1.0 } else { 0.0 },
                    false,
                    1.0,
                    s,
                );
            } else if hovered {
                ui.painter().circle_filled(c, 9.5 * sk, skin.hover_fill);
            }
        }
        let fg = if hovered {
            skin.text_primary
        } else {
            skin.text_secondary
        };
        paint_header_gear_icon(ui.painter(), c, 11.6 * sk, fg);
        // 保留透明布局节点以兼容无头测试按符号定位按钮
        let g = ui.painter().layout_no_wrap(
            "⚙".to_string(),
            tfont(Surface::Panel, TypeRole::Caption, s),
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

#[allow(dead_code)]
pub(in crate::ui::paw_panel) fn header_gear_circle_btn(ui: &mut egui::Ui, s: f32) -> egui::Response {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(20.0 * s), Sense::hover());
    header_gear_at(ui, rect, s, &active_desktop_skin(ui.ctx()))
}

pub(super) const TOOLBOX_HEADER_BLUE: Color32 = Color32::from_rgb(0x00, 0x7A, 0xFF);

/// 绘制迷你矢量拼图块图标（顶凸圆榫 + 右凸圆榫 + 左内凹卯口，光学居中 `[-0.415, +0.415] * size`）。
fn paint_header_puzzle_icon(
    painter: &egui::Painter,
    center: Pos2,
    size: f32,
    color: Color32,
) {
    let sw = (size * 0.105).clamp(1.0, 1.35);
    let at = |x: f32, y: f32| center + Vec2::new(x - 0.025, y + 0.025) * size;
    let push_arc = |pts: &mut Vec<Pos2>, cx: f32, cy: f32, r: f32, a0: f32, a1: f32, steps: usize| {
        for i in 0..=steps {
            let a = a0 + (a1 - a0) * (i as f32 / steps as f32);
            pts.push(at(cx + r * a.cos(), cy + r * a.sin()));
        }
    };

    let bx0 = -0.39_f32;
    let bx1 = 0.19_f32;
    let by0 = -0.19_f32;
    let by1 = 0.39_f32;
    let mx = (bx0 + bx1) * 0.5;
    let my = (by0 + by1) * 0.5;
    let cr = 0.08_f32;

    let tab_off = 0.115_f32;
    let tab_r = 0.135_f32;
    let tab_dx = (tab_r * tab_r - tab_off * tab_off).sqrt();

    let sock_off = 0.06_f32;
    let sock_r = 0.115_f32;
    let sock_dy = (sock_r * sock_r - sock_off * sock_off).sqrt();

    let mut pts = Vec::with_capacity(64);
    // 1. 顶边左段 -> 顶凸圆榫（顺时针过正上方）
    let top_a0 = tab_off.atan2(-tab_dx);
    let top_a1 = tab_off.atan2(tab_dx) + TAU;
    push_arc(&mut pts, mx, by0 - tab_off, tab_r, top_a0, top_a1, 12);
    // 2. 右上圆角
    push_arc(
        &mut pts,
        bx1 - cr,
        by0 + cr,
        cr,
        -std::f32::consts::FRAC_PI_2,
        0.0,
        4,
    );
    // 3. 右凸圆榫（顺时针过正右方）
    let right_a0 = (-tab_dx).atan2(-tab_off);
    let right_a1 = tab_dx.atan2(-tab_off);
    push_arc(&mut pts, bx1 + tab_off, my, tab_r, right_a0, right_a1, 12);
    // 4. 右下圆角
    push_arc(
        &mut pts,
        bx1 - cr,
        by1 - cr,
        cr,
        0.0,
        std::f32::consts::FRAC_PI_2,
        4,
    );
    // 5. 左下圆角
    push_arc(
        &mut pts,
        bx0 + cr,
        by1 - cr,
        cr,
        std::f32::consts::FRAC_PI_2,
        std::f32::consts::PI,
        4,
    );
    // 6. 左内凹卯口（逆时针向内弧入）
    let sock_a0 = sock_dy.atan2(-sock_off);
    let sock_a1 = (-sock_dy).atan2(-sock_off);
    push_arc(&mut pts, bx0 + sock_off, my, sock_r, sock_a0, sock_a1, 10);
    // 7. 左上圆角
    push_arc(
        &mut pts,
        bx0 + cr,
        by0 + cr,
        cr,
        std::f32::consts::PI,
        1.5 * std::f32::consts::PI,
        4,
    );

    painter.add(egui::Shape::closed_line(pts, Stroke::new(sw, color)));
}

pub(super) fn toolbox_plugin_manager_button(
    ui: &mut egui::Ui,
    right_x: &mut f32,
    center_y: f32,
    scale: f32,
    skin: &DesktopSkinPalette,
) -> egui::Response {
    let label = "插件管理";
    let base_ink = skin.workbench_accent(TOOLBOX_HEADER_BLUE);
    let text = ui.painter().layout_no_wrap(
        label.to_owned(),
        tfont(Surface::Panel, TypeRole::Caption, scale),
        base_ink,
    );
    let icon_sz = 12.0 * scale;
    let pad_l = 4.0 * scale;
    let icon_gap = 3.0 * scale;
    let pad_r = 4.5 * scale;
    let size = Vec2::new(
        pad_l + icon_sz + icon_gap + text.size().x + pad_r,
        19.5 * scale,
    );
    let rect = Rect::from_min_size(
        Pos2::new(*right_x - size.x, center_y - size.y * 0.5),
        size,
    );
    *right_x = rect.left() - 3.5 * scale;

    let response = ui
        .interact(rect, ui.id().with("hdr_tb_plugin_manager"), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), label)
    });
    if ui.is_rect_visible(rect) {
        let highlighted = response.hovered() || response.has_focus();
        let pressed = response.is_pointer_button_down_on();
        let draw_r = if pressed { rect.shrink(0.35 * scale) } else { rect };
        let r = draw_r.height() * 0.5;
        if highlighted || pressed {
            if skin.is_liquid_glass {
                crate::ui::theme::paint_ios26_glass_droplet(
                    ui.painter(),
                    draw_r,
                    r,
                    if highlighted { 1.0 } else { 0.0 },
                    if pressed { 1.0 } else { 0.0 },
                    false,
                    1.0,
                    scale,
                );
            } else if highlighted {
                ui.painter().rect_filled(draw_r, r, skin.hover_fill);
            }
        }
        let ink = if highlighted && !skin.is_liquid_glass {
            ensure_contrast_over(base_ink, skin.hover_fill, 4.5)
        } else {
            base_ink
        };
        let icon_center = Pos2::new(draw_r.left() + pad_l + icon_sz * 0.5, center_y);
        paint_header_puzzle_icon(ui.painter(), icon_center, icon_sz, ink);
        let text_left = Pos2::new(
            draw_r.left() + pad_l + icon_sz + icon_gap - text.mesh_bounds.left(),
            center_y - text.mesh_bounds.center().y,
        );
        paint_crisp_galley(ui.painter(), text_left, text, ink);
    }
    response
}

#[allow(clippy::too_many_arguments)]
pub(super) fn header_action_pill_right(
    ui: &mut egui::Ui,
    id_salt: impl std::hash::Hash,
    right_x: &mut f32,
    cy: f32,
    label: &str,
    min_label_for_width: Option<&str>,
    confirm_danger: bool,
    s: f32,
) -> egui::Response {
    header_action_pill_right_inner(
        ui,
        id_salt,
        right_x,
        cy,
        label,
        min_label_for_width,
        false,
        None,
        confirm_danger,
        s,
    )
}

#[allow(clippy::too_many_arguments)]
pub(super) fn header_action_pill_right_inner(
    ui: &mut egui::Ui,
    id_salt: impl std::hash::Hash,
    right_x: &mut f32,
    cy: f32,
    label: &str,
    min_label_for_width: Option<&str>,
    selected: bool,
    selected_accent: Option<Color32>,
    confirm_danger: bool,
    s: f32,
) -> egui::Response {
    let skin = active_desktop_skin(ui.ctx());
    let font = tfont(Surface::Panel, TypeRole::Caption, s);
    let g = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font.clone(), skin.text_primary);
    let min_w = min_label_for_width.map_or(0.0, |ref_lbl| {
        ui.painter()
            .layout_no_wrap(ref_lbl.to_owned(), font, skin.text_primary)
            .size()
            .x
    });
    let text_w = g.size().x.max(min_w);
    let w = text_w + 11.0 * s;
    let h = 19.5 * s;
    let rect = Rect::from_min_size(Pos2::new(*right_x - w, cy - h * 0.5), Vec2::new(w, h));
    *right_x = rect.left() - 3.5 * s;

    let resp = ui
        .interact(rect, ui.id().with(id_salt), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    resp.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), label)
    });
    if ui.is_rect_visible(rect) {
        let pressed = resp.is_pointer_button_down_on();
        let draw_r = if pressed { rect.shrink(0.4 * s) } else { rect };
        let r = draw_r.height() * 0.5;
        let fg = if confirm_danger {
            let bg = if skin.is_dark {
                if resp.hovered() {
                    Color32::from_rgb(132, 34, 42)
                } else {
                    Color32::from_rgb(106, 28, 36)
                }
            } else if resp.hovered() {
                mix_rgb(skin.coral_soft, skin.coral, 0.22)
            } else {
                skin.coral_soft
            };
            ui.painter().rect_filled(draw_r, r, bg);
            if skin.is_dark {
                Color32::WHITE
            } else {
                skin.workbench_accent(skin.coral)
            }
        } else if let Some(raw_accent) = selected.then_some(selected_accent).flatten() {
            let accent = skin.workbench_accent(raw_accent);
            if skin.is_liquid_glass {
                crate::ui::theme::paint_ios26_glass_droplet(
                    ui.painter(),
                    draw_r,
                    r,
                    if resp.hovered() { 1.0 } else { 0.0 },
                    if pressed { 1.0 } else { 0.0 },
                    true,
                    1.0,
                    s,
                );
                accent
            } else {
                let bg = mix_rgb(
                    skin.surface,
                    accent,
                    if skin.is_dark {
                        if resp.hovered() { 0.30 } else { 0.22 }
                    } else if resp.hovered() {
                        0.22
                    } else {
                        0.14
                    },
                );
                ui.painter().rect_filled(draw_r, r, bg);
                ensure_contrast_over(accent, bg, 4.5)
            }
        } else {
            if selected || resp.hovered() || pressed {
                if skin.is_liquid_glass {
                    crate::ui::theme::paint_ios26_glass_droplet(
                        ui.painter(),
                        draw_r,
                        r,
                        if resp.hovered() { 1.0 } else { 0.0 },
                        if pressed { 1.0 } else { 0.0 },
                        selected,
                        1.0,
                        s,
                    );
                } else if selected {
                    ui.painter().rect_filled(draw_r, r, skin.selected_pill);
                } else if resp.hovered() {
                    ui.painter().rect_filled(draw_r, r, skin.hover_fill);
                }
            }
            if selected || resp.hovered() {
                skin.text_primary
            } else {
                skin.text_secondary
            }
        };
        paint_crisp_galley(
            ui.painter(),
            draw_r.center() - g.mesh_bounds.center().to_vec2(),
            g,
            fg,
        );
    }
    resp
}

pub(super) fn weather_refresh_button(
    ui: &mut egui::Ui,
    right_x: &mut f32,
    center_y: f32,
    scale: f32,
    skin: &DesktopSkinPalette,
) -> egui::Response {
    let label = "刷新";
    let text = ui.painter().layout_no_wrap(
        label.to_owned(),
        tfont(Surface::Panel, TypeRole::Caption, scale),
        skin.text_secondary,
    );
    let size = Vec2::new(text.size().x + 22.0 * scale, 19.5 * scale);
    let rect = Rect::from_min_size(
        Pos2::new(*right_x - size.x, center_y - size.y * 0.5),
        size,
    );
    *right_x = rect.left() - 3.5 * scale;
    let response = ui
        .interact(rect, ui.id().with("hdr_weather_refresh"), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), label)
    });
    if ui.is_rect_visible(rect) {
        let highlighted = response.hovered() || response.has_focus();
        let pressed = response.is_pointer_button_down_on();
        let ink = if highlighted { skin.text_primary } else { skin.text_secondary };
        if highlighted || pressed {
            if skin.is_liquid_glass {
                crate::ui::theme::paint_ios26_glass_droplet(
                    ui.painter(),
                    if pressed { rect.shrink(0.35 * scale) } else { rect },
                    rect.height() * 0.5,
                    if highlighted { 1.0 } else { 0.0 },
                    if pressed { 1.0 } else { 0.0 },
                    false,
                    1.0,
                    scale,
                );
            } else if highlighted {
                ui.painter().rect_filled(rect, rect.height() * 0.5, skin.hover_fill);
            }
        }
        crate::ui::island_paint::paint_reset_spin(
            ui.painter(),
            Pos2::new(rect.left() + 8.0 * scale, center_y),
            0.0,
            ink,
            0.52 * scale,
        );
        let baseline_left = Pos2::new(rect.left() + 16.0 * scale, center_y)
            - Vec2::new(text.mesh_bounds.left(), text.mesh_bounds.center().y);
        paint_crisp_galley(ui.painter(), baseline_left, text, ink);
    }
    response
}
