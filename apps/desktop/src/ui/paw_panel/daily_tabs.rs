//! 专注、久坐与养宠日常陪伴页。

mod care;
mod focus;
mod sedentary;
#[cfg(test)]
mod tests;

use super::*;
use crate::ui::theme::{tfont_w, Surface, TypeRole};

pub(super) fn fit_single_line(
    ui: &egui::Ui,
    text: &str,
    font: FontId,
    color: Color32,
    max_w: f32,
) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple(
        text.to_owned(),
        font,
        color,
        max_w.max(1.0),
    );
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    ui.ctx().fonts(|f| f.layout_job(job))
}

pub(super) fn paint_thin_bar(
    painter: &egui::Painter,
    rect: Rect,
    ratio: f32,
    track: Color32,
    fill: Color32,
    s: f32,
) {
    let h = (3.5 * s).max(2.6);
    let rail = Rect::from_center_size(rect.center(), Vec2::new(rect.width(), h));
    let r = h * 0.5;
    painter.rect_filled(rail, r, track);
    let f = ratio.clamp(0.0, 1.0);
    if f > 0.004 {
        let w = (rail.width() * f).max(h).min(rail.width());
        painter.rect_filled(Rect::from_min_size(rail.min, Vec2::new(w, h)), r, fill);
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn paint_capsule_label_btn(
    ui: &mut egui::Ui,
    label: &str,
    size: Vec2,
    bg_rest: Color32,
    bg_hover: Color32,
    fg: Color32,
    role: TypeRole,
    weight: Weight,
    s: f32,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    resp.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), label)
    });
    if ui.is_rect_visible(rect) {
        let pressed = resp.is_pointer_button_down_on();
        let draw = if pressed { rect.shrink(0.45 * s) } else { rect };
        let bg = if resp.hovered() { bg_hover } else { bg_rest };
        ui.painter().rect_filled(draw, draw.height() * 0.5, bg);
        let g = fit_single_line(
            ui,
            label,
            tfont_w(Surface::Panel, role, weight, s),
            fg,
            draw.width() - 6.0 * s,
        );
        paint_crisp_galley(
            &ui.painter().with_clip_rect(draw),
            draw.center() - g.size() * 0.5,
            g,
            fg,
        );
    }
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn paint_auto_capsule_btn(
    ui: &mut egui::Ui,
    label: &str,
    h: f32,
    pad_x: f32,
    bg_rest: Color32,
    bg_hover: Color32,
    fg: Color32,
    role: TypeRole,
    weight: Weight,
    s: f32,
) -> egui::Response {
    let g = ui.painter().layout_no_wrap(
        label.to_owned(),
        tfont_w(Surface::Panel, role, weight, s),
        fg,
    );
    let w = (g.size().x + pad_x * 2.0).min(ui.available_width().max(28.0 * s));
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, h), Sense::click());
    resp.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), label)
    });
    if ui.is_rect_visible(rect) {
        let pressed = resp.is_pointer_button_down_on();
        let draw = if pressed { rect.shrink(0.45 * s) } else { rect };
        let bg = if resp.hovered() { bg_hover } else { bg_rest };
        ui.painter().rect_filled(draw, draw.height() * 0.5, bg);
        paint_crisp_galley(
            &ui.painter().with_clip_rect(draw),
            draw.center() - g.size() * 0.5,
            g,
            fg,
        );
    }
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn paint_sedentary_toggle_switch(
    ui: &egui::Ui,
    rect: Rect,
    id: &'static str,
    enabled: bool,
    reduce_motion: bool,
    track_off: Color32,
    track_on: Color32,
    knob_off: Color32,
    knob_on: Color32,
    s: f32,
    animating: &mut bool,
) -> egui::Response {
    let id = ui.id().with(id);
    let response = ui.interact(rect, id, Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::Checkbox,
            ui.is_enabled(),
            enabled,
            "久坐提醒开关",
        )
    });
    let knob_r = (rect.height() * 0.36).max(4.5 * s);
    *animating |= crate::ui::theme::controls::paint_toggle_switch(
        ui,
        rect,
        &response,
        id.with("on"),
        enabled,
        reduce_motion,
        crate::ui::theme::controls::ToggleSwitchStyle {
            track_off,
            track_on,
            knob_off,
            knob_on,
            knob_radius: knob_r,
            pressed_knob_radius: knob_r,
            knob_shadow_alpha: 0,
            hover_lighten: 0.08,
            focus_ring_color: None,
        },
    );
    response.on_hover_cursor(CursorIcon::PointingHand)
}
