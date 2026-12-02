//! 百宝袋小工具箱共享 iOS 原生视觉基元（语意色、内嵌分组卡片、凹槽输入框、分段器、迷你滑动开关、步进胶囊与滚轮归属）。

use super::super::assistant_tabs::mix_tint;
use super::super::tab_helpers::text_edit_wants_focus;
use super::super::*;
use crate::ui::theme::{tfont, tfont_w, Surface, TypeRole, Weight};

// ── iOS 系统标准语意色（经深浅皮肤对比度自适应后使用） ──
pub(super) const IOS_BLUE: Color32 = Color32::from_rgb(0x16, 0x77, 0xFF);
pub(super) const IOS_GREEN: Color32 = Color32::from_rgb(0x30, 0xD1, 0x58);
pub(super) const IOS_EMERALD: Color32 = Color32::from_rgb(0x10, 0xB9, 0x81);
pub(super) const IOS_RED: Color32 = Color32::from_rgb(0xFF, 0x45, 0x3A);
pub(super) const IOS_ORANGE: Color32 = Color32::from_rgb(0xFF, 0x9F, 0x0A);
pub(super) const IOS_YELLOW: Color32 = Color32::from_rgb(0xFF, 0xCC, 0x00);
pub(super) const IOS_BADGE_RED: Color32 = Color32::from_rgb(0xFF, 0x3B, 0x30);

/// 计算 iOS Inset Grouped 卡片在不同皮肤下的干净底色（深色微抬升、浅色温润瓷白）。
pub(super) fn ios_group_fill(skin: &DesktopSkinPalette) -> Color32 {
    if skin.is_liquid_glass {
        if skin.is_dark {
            Color32::from_rgba_unmultiplied(36, 40, 48, 168)
        } else {
            Color32::from_rgba_unmultiplied(255, 255, 255, 178)
        }
    } else if skin.is_dark {
        let c = mix_tint(skin.surface, skin.surface_elevated, 0.78);
        Color32::from_rgb(c.r(), c.g(), c.b())
    } else {
        let c = mix_tint(skin.surface, skin.stage_card, 0.88);
        Color32::from_rgb(c.r(), c.g(), c.b())
    }
}

/// 计算 iOS 凹槽控件（搜索框、输入框、分段底轨）的柔和凹陷底色。
pub(super) fn ios_well_fill(skin: &DesktopSkinPalette) -> Color32 {
    if skin.is_dark {
        let c = mix_tint(skin.surface, Color32::BLACK, 0.24);
        Color32::from_rgb(c.r(), c.g(), c.b())
    } else {
        let c = mix_tint(skin.surface, skin.segmented_well, 0.82);
        Color32::from_rgb(c.r(), c.g(), c.b())
    }
}

/// 绘制 iOS 风格内嵌分组卡片（微投影 + 洁净底面 + 顶部微高光边）。
pub(super) fn paint_ios_group_card(
    painter: &egui::Painter,
    rect: Rect,
    radius: f32,
    skin: &DesktopSkinPalette,
    s: f32,
) {
    let shadow_alpha = if skin.is_dark { 30 } else { 10 };
    painter.rect_filled(
        rect.translate(Vec2::new(0.0, 1.0 * s)),
        radius,
        Color32::from_black_alpha(shadow_alpha),
    );
    painter.rect_filled(rect, radius, ios_group_fill(skin));
    let rim = if skin.is_dark {
        Color32::from_rgba_unmultiplied(255, 255, 255, 18)
    } else {
        Color32::from_rgba_unmultiplied(0, 0, 0, 12)
    };
    painter.rect_stroke(rect, radius, Stroke::new(0.8_f32, rim), StrokeKind::Inside);
}

/// iOS 极细柔和内部分隔线颜色（网格线与列表分隔共用）。
pub(super) fn ios_divider_color(skin: &DesktopSkinPalette) -> Color32 {
    if skin.is_dark {
        Color32::from_rgba_unmultiplied(255, 255, 255, 16)
    } else {
        Color32::from_rgba_unmultiplied(15, 23, 42, 14)
    }
}

/// 绘制 iOS 风格列表行内缩分隔线（默认避开左侧图标与右侧边距）。
pub(super) fn paint_ios_inset_divider(
    painter: &egui::Painter,
    left_x: f32,
    right_x: f32,
    y: f32,
    skin: &DesktopSkinPalette,
) {
    if right_x <= left_x + 2.0 {
        return;
    }
    let col = ios_divider_color(skin);
    painter.line_segment(
        [Pos2::new(left_x, y), Pos2::new(right_x, y)],
        Stroke::new(0.75_f32, col),
    );
}

/// 当指针位于指定矩形内时声明本帧面板滚轮归属权，阻止顶层工作台滚轮切页。
pub(super) fn own_panel_wheel_in_rect(ui: &egui::Ui, rect: Rect) {
    let ptr_in = ui.rect_contains_pointer(rect)
        || ui
            .ctx()
            .input(|i| {
                i.pointer
                    .hover_pos()
                    .or_else(|| i.pointer.latest_pos())
                    .or_else(|| i.pointer.interact_pos())
            })
            .is_some_and(|p| rect.contains(p));
    if ptr_in {
        super::super::mark_panel_wheel_owned(ui.ctx());
    }
}

/// 紧凑版 iOS 风格胶囊滑动开关（29×16.5pt，带平滑弹性动画与纯白带影圆钮）。
pub(super) fn ios_mini_switch(
    ui: &mut egui::Ui,
    id_salt: impl std::hash::Hash,
    value: bool,
    active_col: Color32,
    label: &str,
    skin: &DesktopSkinPalette,
    s: f32,
) -> egui::Response {
    let w = 29.0 * s;
    let h = 16.5 * s;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, h), Sense::click());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Checkbox, true, value, label));
    let id = ui.make_persistent_id(id_salt);
    let off_col = if skin.is_dark {
        Color32::from_rgb(72, 74, 82)
    } else {
        Color32::from_rgb(208, 212, 218)
    };
    let knob_r = (h * 0.5 - 1.8 * s).max(4.5 * s);
    crate::ui::theme::controls::paint_toggle_switch(
        ui,
        rect,
        &resp,
        id,
        value,
        false,
        crate::ui::theme::controls::ToggleSwitchStyle {
            track_off: off_col,
            track_on: active_col,
            knob_off: Color32::WHITE,
            knob_on: Color32::WHITE,
            knob_radius: knob_r,
            pressed_knob_radius: knob_r,
            knob_shadow_alpha: 32,
            hover_lighten: 0.0,
            focus_ring_color: None,
        },
    );
    resp
}

/// 紧凑版 iOS 分段控制器（凹槽底轨 + 悬浮高光白/黑胶囊滑块）。
pub(super) fn ios_segmented_control<T: Copy + PartialEq>(
    ui: &mut egui::Ui,
    current: T,
    options: &[(T, &str)],
    skin: &DesktopSkinPalette,
    s: f32,
) -> Option<T> {
    let mut picked = None;
    let h = 20.0 * s;
    let pad = 2.0 * s;
    let inner_h = h - pad * 2.0;
    let font_sel = tfont_w(Surface::Panel, TypeRole::Caption, Weight::Bold, s);
    let font_idle = tfont(Surface::Panel, TypeRole::Caption, s);

    let mut specs = Vec::with_capacity(options.len());
    let mut total_w = pad * 2.0;
    for &(val, lbl) in options {
        let sel = val == current;
        let g = ui.painter().layout_no_wrap(
            lbl.to_string(),
            if sel {
                font_sel.clone()
            } else {
                font_idle.clone()
            },
            if sel {
                skin.text_primary
            } else {
                skin.text_secondary
            },
        );
        let item_w = (g.size().x + 11.0 * s).max(34.0 * s);
        total_w += item_w;
        specs.push((val, lbl, sel, g, item_w));
    }

    let (outer_r, _) = ui.allocate_exact_size(Vec2::new(total_w, h), Sense::hover());
    if ui.is_rect_visible(outer_r) {
        ui.painter().rect_filled(outer_r, 6.5 * s, ios_well_fill(skin));
        ui.painter().rect_stroke(
            outer_r,
            6.5 * s,
            Stroke::new(0.75_f32, skin.hairline),
            StrokeKind::Inside,
        );
    }

    let mut cur_x = outer_r.left() + pad;
    for (idx, (val, lbl, sel, g, item_w)) in specs.into_iter().enumerate() {
        let item_r =
            Rect::from_min_size(Pos2::new(cur_x, outer_r.top() + pad), Vec2::new(item_w, inner_h));
        cur_x += item_w;
        let resp = ui
            .interact(item_r, ui.id().with(("ios_seg", idx, lbl)), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        resp.widget_info(|| {
            egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, sel, lbl)
        });
        if ui.is_rect_visible(item_r) {
            if sel {
                let thumb_bg = if skin.is_dark {
                    Color32::from_rgb(76, 80, 90)
                } else {
                    Color32::WHITE
                };
                ui.painter().rect_filled(
                    item_r.translate(Vec2::new(0.0, 0.8 * s)),
                    5.0 * s,
                    Color32::from_black_alpha(if skin.is_dark { 45 } else { 18 }),
                );
                ui.painter().rect_filled(item_r, 5.0 * s, thumb_bg);
                ui.painter().rect_stroke(
                    item_r,
                    5.0 * s,
                    Stroke::new(
                        0.7_f32,
                        if skin.is_dark {
                            Color32::from_rgba_unmultiplied(255, 255, 255, 22)
                        } else {
                            Color32::from_rgba_unmultiplied(0, 0, 0, 14)
                        },
                    ),
                    StrokeKind::Inside,
                );
            } else if resp.hovered() {
                ui.painter().rect_filled(item_r, 5.0 * s, skin.hover_fill);
            }
            let fg = if sel || resp.hovered() {
                skin.text_primary
            } else {
                skin.text_secondary
            };
            paint_crisp_galley(
                ui.painter(),
                item_r.center() - g.mesh_bounds.center().to_vec2(),
                g,
                fg,
            );
        }
        if resp.clicked() && !sel {
            picked = Some(val);
        }
    }
    picked
}

/// 紧凑版 iOS 一体化步进胶囊：`[ − | 数值 | + ]`。
#[allow(clippy::too_many_arguments)]
pub(super) fn ios_stepper_pill(
    ui: &mut egui::Ui,
    id_salt: impl std::hash::Hash,
    dec_lbl: &str,
    value_txt: &str,
    inc_lbl: &str,
    value_col: Color32,
    skin: &DesktopSkinPalette,
    s: f32,
) -> i32 {
    let h = 20.0 * s;
    let btn_w = (if dec_lbl.len() > 2 { 22.0 } else { 19.0 }) * s;
    let val_w = 34.0 * s;
    let total_w = btn_w * 2.0 + val_w;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(total_w, h), Sense::hover());

    let dec_r = Rect::from_min_size(rect.min, Vec2::new(btn_w, h));
    let val_r = Rect::from_min_size(Pos2::new(dec_r.right(), rect.top()), Vec2::new(val_w, h));
    let inc_r = Rect::from_min_size(Pos2::new(val_r.right(), rect.top()), Vec2::new(btn_w, h));

    let dec_resp = ui
        .interact(dec_r, ui.id().with((&id_salt, "dec")), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    let inc_resp = ui
        .interact(inc_r, ui.id().with((&id_salt, "inc")), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    dec_resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, dec_lbl));
    inc_resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, inc_lbl));

    if ui.is_rect_visible(rect) {
        let r = 6.5 * s;
        let r_u8 = r.round() as u8;
        ui.painter().rect_filled(rect, r, ios_well_fill(skin));
        if dec_resp.hovered() {
            ui.painter().rect_filled(
                dec_r,
                egui::CornerRadius {
                    nw: r_u8,
                    ne: 0,
                    sw: r_u8,
                    se: 0,
                },
                skin.hover_fill,
            );
        }
        if inc_resp.hovered() {
            ui.painter().rect_filled(
                inc_r,
                egui::CornerRadius {
                    nw: 0,
                    ne: r_u8,
                    sw: 0,
                    se: r_u8,
                },
                skin.hover_fill,
            );
        }
        ui.painter().rect_stroke(
            rect,
            r,
            Stroke::new(0.75_f32, skin.hairline),
            StrokeKind::Inside,
        );
        let sep_col = skin.hairline;
        ui.painter().line_segment(
            [
                Pos2::new(dec_r.right(), rect.top() + 4.0 * s),
                Pos2::new(dec_r.right(), rect.bottom() - 4.0 * s),
            ],
            Stroke::new(0.75_f32, sep_col),
        );
        ui.painter().line_segment(
            [
                Pos2::new(val_r.right(), rect.top() + 4.0 * s),
                Pos2::new(val_r.right(), rect.bottom() - 4.0 * s),
            ],
            Stroke::new(0.75_f32, sep_col),
        );

        let dec_fg = if dec_resp.hovered() {
            skin.text_primary
        } else {
            skin.text_secondary
        };
        let gd = ui.painter().layout_no_wrap(
            dec_lbl.to_string(),
            tfont_w(Surface::Panel, TypeRole::Caption, Weight::Bold, s),
            dec_fg,
        );
        paint_crisp_galley(
            ui.painter(),
            dec_r.center() - gd.mesh_bounds.center().to_vec2(),
            gd,
            dec_fg,
        );
        let gv = ui.painter().layout_no_wrap(
            value_txt.to_string(),
            tfont_w(Surface::Panel, TypeRole::Caption, Weight::Bold, s),
            value_col,
        );
        paint_crisp_galley(
            ui.painter(),
            val_r.center() - gv.mesh_bounds.center().to_vec2(),
            gv,
            value_col,
        );
        let inc_fg = if inc_resp.hovered() {
            skin.text_primary
        } else {
            skin.text_secondary
        };
        let gi = ui.painter().layout_no_wrap(
            inc_lbl.to_string(),
            tfont_w(Surface::Panel, TypeRole::Caption, Weight::Bold, s),
            inc_fg,
        );
        paint_crisp_galley(
            ui.painter(),
            inc_r.center() - gi.mesh_bounds.center().to_vec2(),
            gi,
            inc_fg,
        );
    }

    if dec_resp.clicked() {
        -1
    } else if inc_resp.clicked() {
        1
    } else {
        0
    }
}

/// 紧凑版 iOS 凹槽单行输入框（支持 `WS_EX_NOACTIVATE` 焦点检测、外框点击透传与聚焦蓝框），返回 `(focused, changed)`。
#[allow(clippy::too_many_arguments)]
pub(super) fn ios_recessed_text_input(
    ui: &mut egui::Ui,
    id_salt: &str,
    value: &mut String,
    hint: &str,
    width: f32,
    height: f32,
    focus_once: bool,
    skin: &DesktopSkinPalette,
    s: f32,
) -> (bool, bool) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    ui.painter().rect_filled(rect, 6.5 * s, ios_well_fill(skin));
    let resp = ui
        .allocate_new_ui(
            egui::UiBuilder::new().max_rect(rect.shrink2(Vec2::new(5.5 * s, 2.0 * s))),
            |ui| {
                ui.add_sized(
                    ui.available_size(),
                    egui::TextEdit::singleline(value)
                        .id_salt(id_salt)
                        .font(tfont(Surface::Panel, TypeRole::Footnote, s))
                        .text_color(skin.text_primary)
                        .hint_text(hint)
                        .frame(false),
                )
            },
        )
        .inner;
    if focus_once
        || (ui.input(|i| i.pointer.primary_pressed() || i.pointer.primary_clicked())
            && ui.rect_contains_pointer(rect))
    {
        resp.request_focus();
    }
    let ime_active = ui.ctx().viewport(|v| v.ime_owns_keys || v.ime_composing);
    let focused = text_edit_wants_focus(&resp)
        || (ime_active && ui.ctx().memory(|m| m.has_focus(resp.id)));
    ui.painter().rect_stroke(
        rect,
        6.5 * s,
        Stroke::new(
            if focused { 1.2_f32 } else { 0.75_f32 },
            if focused { IOS_BLUE } else { skin.hairline },
        ),
        StrokeKind::Inside,
    );
    (focused, resp.changed())
}

pub(super) fn toolbox_pill_btn(
    ui: &mut egui::Ui,
    label: &str,
    active: bool,
    dot_color: Option<Color32>,
    accent: Color32,
    skin: &DesktopSkinPalette,
    s: f32,
) -> egui::Response {
    let fg = if active {
        skin.text_primary
    } else {
        skin.text_secondary
    };
    let font = tfont_w(
        Surface::Panel,
        TypeRole::Caption,
        if active {
            Weight::Bold
        } else {
            Weight::Regular
        },
        s,
    );
    let g = ui.painter().layout_no_wrap(label.to_string(), font, fg);
    let dot_w = if dot_color.is_some() { 7.0 * s } else { 0.0 };
    let pad_x = 8.0 * s;
    let h = 19.5 * s;
    let sz = Vec2::new(g.size().x + pad_x * 2.0 + dot_w, h);
    let (rect, resp) = ui.allocate_exact_size(sz, Sense::click());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    resp.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, active, label)
    });
    if ui.is_rect_visible(rect) {
        let bg = if active {
            let raw = mix_tint(skin.surface, accent, if skin.is_dark { 0.30 } else { 0.16 });
            Color32::from_rgb(raw.r(), raw.g(), raw.b())
        } else if resp.hovered() {
            skin.neutral_chip_hover
        } else {
            ios_well_fill(skin)
        };
        let draw_fg = if active {
            if skin.is_dark {
                ensure_contrast_over(mix_tint(accent, Color32::WHITE, 0.38), bg, 4.5)
            } else {
                ensure_contrast_over(accent, bg, 4.5)
            }
        } else if resp.hovered() {
            skin.text_primary
        } else {
            skin.text_secondary
        };
        ui.painter()
            .rect_filled(rect, h * 0.5, Color32::from_rgb(bg.r(), bg.g(), bg.b()));
        if active {
            ui.painter().rect_stroke(
                rect,
                h * 0.5,
                Stroke::new(
                    0.75_f32,
                    Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 72),
                ),
                StrokeKind::Inside,
            );
        }
        let mut text_left = rect.left() + pad_x;
        if let Some(dc) = dot_color {
            ui.painter()
                .circle_filled(Pos2::new(text_left + 2.2 * s, rect.center().y), 2.4 * s, dc);
            text_left += dot_w;
        }
        let draw_g = ui.painter().layout_no_wrap(
            label.to_string(),
            tfont_w(
                Surface::Panel,
                TypeRole::Caption,
                if active {
                    Weight::Bold
                } else {
                    Weight::Regular
                },
                s,
            ),
            draw_fg,
        );
        paint_crisp_galley(
            ui.painter(),
            Pos2::new(text_left, rect.center().y - draw_g.mesh_bounds.center().y),
            draw_g,
            draw_fg,
        );
    }
    resp
}

pub(super) fn toolbox_action_chip(
    ui: &mut egui::Ui,
    label: &str,
    primary: bool,
    accent: Color32,
    skin: &DesktopSkinPalette,
    s: f32,
) -> egui::Response {
    let (bg_base, fg_base) = if primary {
        skin.primary_action_colors(accent)
    } else {
        (ios_well_fill(skin), skin.text_secondary)
    };
    let font = tfont_w(
        Surface::Panel,
        TypeRole::Caption,
        if primary {
            Weight::Bold
        } else {
            Weight::Medium
        },
        s,
    );
    let g = ui
        .painter()
        .layout_no_wrap(label.to_string(), font.clone(), fg_base);
    let pad_x = 9.0 * s;
    let h = 19.5 * s;
    let sz = Vec2::new((g.size().x + pad_x * 2.0).max(24.0 * s), h);
    let (rect, resp) = ui.allocate_exact_size(sz, Sense::click());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label));
    if ui.is_rect_visible(rect) {
        let pressed = resp.is_pointer_button_down_on();
        let draw_r = if pressed { rect.shrink(0.35 * s) } else { rect };
        let bg = if primary {
            if resp.hovered() {
                mix_tint(bg_base, Color32::WHITE, 0.12)
            } else {
                bg_base
            }
        } else if resp.hovered() {
            skin.neutral_chip_hover
        } else {
            bg_base
        };
        let fg = if primary {
            fg_base
        } else if resp.hovered() {
            skin.text_primary
        } else {
            fg_base
        };
        ui.painter().rect_filled(
            draw_r,
            draw_r.height() * 0.5,
            Color32::from_rgb(bg.r(), bg.g(), bg.b()),
        );
        let draw_g = ui.painter().layout_no_wrap(label.to_string(), font, fg);
        paint_crisp_galley(
            ui.painter(),
            draw_r.center() - draw_g.mesh_bounds.center().to_vec2(),
            draw_g,
            fg,
        );
    }
    resp
}
