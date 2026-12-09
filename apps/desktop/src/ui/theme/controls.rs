//! 定制高质感交互控件（开关、分段选择器、数字/时刻步进器、状态胶囊、下拉菜单与轻立体按键）。

use super::fonts::{paint_crisp_galley, Weight};
use super::palettes::{
    active_desktop_skin, mix_rgb, relative_luminance, settings_scoped_style, SettingsPalette,
};
use super::typography::{sfont, sfont_w, tfont_w, Surface, TypeRole};
use eframe::egui::{self, Color32, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};
use std::ops::RangeInclusive;

// ==================== 定制高质感交互控件 ====================

fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let mix = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgba_unmultiplied(
        mix(a.r(), b.r()),
        mix(a.g(), b.g()),
        mix(a.b(), b.b()),
        mix(a.a(), b.a()),
    )
}

/// 参数化胶囊拨动开关样式配置（零堆分配值类型，供设置页与百宝袋各分页复用）。
#[derive(Clone, Copy, Debug)]
pub(crate) struct ToggleSwitchStyle {
    pub track_off: Color32,
    pub track_on: Color32,
    pub knob_off: Color32,
    pub knob_on: Color32,
    pub knob_radius: f32,
    pub pressed_knob_radius: f32,
    pub knob_shadow_alpha: u8,
    pub hover_lighten: f32,
    pub focus_ring_color: Option<Color32>,
}

/// 统一胶囊拨动开关动画推进与绘制基元：支持自定义轨道 `Rect`、双态轨/钮色、按压微胀、柔影、悬停提亮与焦点环，
/// 返回本帧开关是否仍处于过渡动画中。
#[allow(clippy::too_many_arguments)]
pub(crate) fn paint_toggle_switch(
    ui: &egui::Ui,
    rect: Rect,
    response: &egui::Response,
    animation_id: egui::Id,
    checked: bool,
    reduce_motion: bool,
    style: ToggleSwitchStyle,
) -> bool {
    let dur = if reduce_motion || ui.style().animation_time <= 0.0 {
        0.0
    } else {
        0.16
    };
    let on_t = ui.ctx().animate_bool_with_time(animation_id, checked, dur);
    let target = if checked { 1.0 } else { 0.0 };
    let animating = (on_t - target).abs() > 0.005;

    if !ui.is_rect_visible(rect) {
        return animating;
    }

    let enabled = ui.is_enabled();
    let radius = rect.height() * 0.5;
    if let Some(focus_col) = style.focus_ring_color {
        if response.has_focus() {
            ui.painter().rect_stroke(
                rect.expand(2.5),
                radius + 2.5,
                Stroke::new(1.35_f32, focus_col),
                StrokeKind::Inside,
            );
        }
    }

    let mut track = lerp_color(style.track_off, style.track_on, on_t);
    if !enabled {
        track = track.gamma_multiply(0.55);
    } else if style.hover_lighten > 0.0 {
        let hot = response.hovered()
            || (style.focus_ring_color.is_none() && response.has_focus());
        let hv_dur = if dur <= 0.0 { 0.0 } else { 0.10 };
        let hover_t = ui
            .ctx()
            .animate_bool_with_time(animation_id.with("hv"), hot, hv_dur);
        if hover_t > 0.001 {
            track = lerp_color(track, Color32::WHITE, hover_t * style.hover_lighten);
        }
    }
    let painter = ui.painter();
    painter.rect_filled(rect, radius, track);

    let knob_r = if enabled && response.is_pointer_button_down_on() {
        style.pressed_knob_radius
    } else {
        style.knob_radius
    };
    let kx = egui::lerp((rect.left() + radius)..=(rect.right() - radius), on_t);
    let cy = rect.center().y;
    if style.knob_shadow_alpha > 0 {
        let shadow_dy = rect.height() * 0.036;
        let shadow_pad = rect.height() * 0.018;
        painter.circle_filled(
            Pos2::new(kx, cy + shadow_dy),
            knob_r + shadow_pad,
            Color32::from_black_alpha(style.knob_shadow_alpha),
        );
    }
    let knob_col = lerp_color(style.knob_off, style.knob_on, on_t);
    painter.circle_filled(Pos2::new(kx, cy), knob_r, knob_col);

    animating
}

/// 统一左右分栏行布局：先自右向左摆放右侧操作控件，再将剩余左侧空间分配给标题/正文（可选严格裁剪防越界）。
#[allow(clippy::too_many_arguments)]
pub(crate) fn split_row_layout(
    ui: &mut egui::Ui,
    height: f32,
    min_total_w: f32,
    min_left_w: f32,
    clip_left: bool,
    left: impl FnOnce(&mut egui::Ui),
    right: impl FnOnce(&mut egui::Ui),
) {
    let w = ui.available_width().max(min_total_w);
    ui.allocate_ui_with_layout(
        Vec2::new(w, height),
        egui::Layout::right_to_left(egui::Align::Center),
        |ui| {
            if clip_left {
                ui.set_max_width(w);
            }
            right(ui);
            let rem = ui.available_width().max(min_left_w);
            ui.allocate_ui_with_layout(
                Vec2::new(rem, height),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.set_max_width(rem);
                    if clip_left {
                        ui.set_max_height(height);
                        let clip = ui.available_rect_before_wrap().intersect(ui.clip_rect());
                        ui.set_clip_rect(clip);
                    }
                    left(ui);
                },
            );
        },
    );
}

/// 丝滑胶囊拨动开关（替代简陋的原生复选框）。
pub fn animated_switch(
    ui: &mut egui::Ui,
    id_salt: impl std::hash::Hash,
    value: &mut bool,
    accent: Color32,
    pal: &SettingsPalette,
) -> bool {
    let id = ui.make_persistent_id(id_salt);
    let (hit_rect, response) = ui.allocate_exact_size(Vec2::new(42.0, 28.0), Sense::click());
    let center = hit_rect.center();
    switch_response(ui, response, center, id, "", value, accent, pal)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn switch_response(
    ui: &egui::Ui,
    response: egui::Response,
    center: Pos2,
    animation_id: egui::Id,
    label: &str,
    value: &mut bool,
    accent: Color32,
    pal: &SettingsPalette,
) -> bool {
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    let resp = &response;
    let rect = Rect::from_center_size(center, Vec2::new(38.0, 21.0));
    let changed = resp.clicked() && ui.is_enabled();
    if changed {
        *value = !*value;
    }
    resp.widget_info(|| egui::WidgetInfo::selected(
        egui::WidgetType::Checkbox, ui.is_enabled(), *value, label,
    ));
    let knob = if ui.is_enabled() {
        Color32::from_rgb(255, 253, 250)
    } else {
        Color32::from_gray(220)
    };
    paint_toggle_switch(
        ui,
        rect,
        resp,
        animation_id,
        *value,
        false,
        ToggleSwitchStyle {
            track_off: pal.switch_off,
            track_on: accent,
            knob_off: knob,
            knob_on: knob,
            knob_radius: 7.8,
            pressed_knob_radius: 8.2,
            knob_shadow_alpha: 36,
            hover_lighten: 0.06,
            focus_ring_color: Some(pal.caramel),
        },
    );
    changed
}

/// 分段胶囊选择器（双轨设计：凹槽底轨 + 纯白/曜石高光悬浮滑块卡片，精确贴合选项宽度）。
pub fn segmented_control<T: Copy + PartialEq>(
    ui: &mut egui::Ui,
    value: &mut T,
    options: &[(T, &str)],
    min_item_w: f32,
    pal: &SettingsPalette,
) -> bool {
    let mut changed = false;
    let mut items = Vec::with_capacity(options.len());
    let mut total_w = 0.0f32;
    let gap = 2.0f32;
    for (idx, (opt, label)) in options.iter().enumerate() {
        let selected = *value == *opt;
        let fg = if selected { pal.text } else { pal.muted };
        let g = ui.painter().layout_no_wrap(
            (*label).to_string(),
            sfont_w(
                TypeRole::Callout,
                if selected {
                    Weight::Medium
                } else {
                    Weight::Regular
                },
            ),
            fg,
        );
        let w = (g.size().x + 15.0).max(min_item_w);
        if idx > 0 {
            total_w += gap;
        }
        total_w += w;
        items.push((*opt, selected, fg, g, w));
    }

    egui::Frame::NONE
        .fill(pal.control_bg)
        .corner_radius(9.5)
        .stroke(Stroke::new(0.75_f32, pal.divider))
        .inner_margin(egui::Margin::same(3))
        .show(ui, |ui| {
            ui.allocate_ui_with_layout(
                Vec2::new(total_w, 25.0),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    for (opt, selected, fg, g, w) in items {
                        let (rect, resp) =
                            ui.allocate_exact_size(Vec2::new(w, 25.0), Sense::click());
                        if resp.clicked() && !selected {
                            *value = opt;
                            changed = true;
                        }
                        resp.widget_info(|| egui::WidgetInfo::selected(
                            egui::WidgetType::SelectableLabel, ui.is_enabled(), *value == opt, g.text(),
                        ));
                        if ui.is_rect_visible(rect) {
                            if selected {
                                ui.painter().rect_filled(
                                    rect.translate(Vec2::new(0.0, 1.0)),
                                    7.0,
                                    pal.selected_pill_shadow,
                                );
                                ui.painter().rect_filled(rect, 7.0, pal.selected_pill);
                                ui.painter().rect_stroke(
                                    rect,
                                    7.0,
                                    Stroke::new(0.85_f32, pal.selected_pill_border),
                                    StrokeKind::Inside,
                                );
                            } else if resp.hovered() {
                                ui.painter()
                                    .rect_filled(rect, 7.0, pal.control_hover.gamma_multiply(0.8));
                            }
                            if resp.has_focus() {
                                ui.painter().rect_stroke(
                                    rect, 7.0, Stroke::new(1.4_f32, pal.caramel), StrokeKind::Inside,
                                );
                            }
                            let text_fg = if !selected && resp.hovered() {
                                pal.text
                            } else {
                                fg
                            };
                            paint_crisp_galley(ui.painter(), rect.center() - g.size() * 0.5, g, text_fg);
                        }
                        resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                    }
                },
            );
        });
    changed
}

fn stepper_slot_btn(
    ui: &mut egui::Ui,
    symbol: &str,
    enabled: bool,
    pal: &SettingsPalette,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(24.0, 24.0), Sense::click());
    if ui.is_rect_visible(rect) {
        if enabled && resp.is_pointer_button_down_on() {
            ui.painter().rect_filled(rect, 6.0, pal.caramel_soft);
        } else if enabled && resp.hovered() {
            ui.painter().rect_filled(rect, 6.0, pal.control_hover);
        }
        let fg = if !enabled {
            pal.muted.gamma_multiply(0.42)
        } else if resp.hovered() {
            pal.caramel
        } else {
            pal.text
        };
        let g = ui
            .painter()
            .layout_no_wrap(symbol.to_string(), sfont(TypeRole::Headline), fg);
        paint_crisp_galley(ui.painter(), rect.center() - g.size() * 0.5, g, fg);
    }
    if enabled {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    }
}

fn paint_stepper_sep(ui: &mut egui::Ui, pal: &SettingsPalette) {
    let (r, _) = ui.allocate_exact_size(Vec2::new(1.0, 15.0), Sense::hover());
    if ui.is_rect_visible(r) {
        ui.painter().line_segment(
            [Pos2::new(r.center().x, r.top()), Pos2::new(r.center().x, r.bottom())],
            Stroke::new(1.0_f32, pal.row_divider),
        );
    }
}

fn configure_inline_number_field_visuals(ui: &mut egui::Ui) {
    let v = ui.visuals_mut();
    v.widgets.inactive.bg_fill = Color32::TRANSPARENT;
    v.widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
    v.widgets.inactive.bg_stroke = Stroke::NONE;
    v.widgets.hovered.bg_fill = Color32::TRANSPARENT;
    v.widgets.hovered.weak_bg_fill = Color32::TRANSPARENT;
    v.widgets.hovered.bg_stroke = Stroke::NONE;
    v.widgets.active.bg_fill = Color32::TRANSPARENT;
    v.widgets.active.weak_bg_fill = Color32::TRANSPARENT;
    v.widgets.active.bg_stroke = Stroke::NONE;
}

/// 一体化数字步进框：`[ − | 数值 | + ]`，严格保持左减右加顺序。
#[allow(clippy::too_many_arguments)]
pub fn number_stepper<N: egui::emath::Numeric>(
    ui: &mut egui::Ui,
    id_salt: impl std::hash::Hash,
    value: &mut N,
    range: RangeInclusive<N>,
    step: f64,
    suffix: &str,
    field_w: f32,
    pal: &SettingsPalette,
) -> bool {
    number_stepper_with_decimals(
        ui, id_salt, value, range, step, suffix, field_w,
        usize::from(!N::INTEGRAL), pal,
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn number_stepper_with_decimals<N: egui::emath::Numeric>(
    ui: &mut egui::Ui,
    id_salt: impl std::hash::Hash,
    value: &mut N,
    range: RangeInclusive<N>,
    step: f64,
    suffix: &str,
    field_w: f32,
    decimals: usize,
    pal: &SettingsPalette,
) -> bool {
    let mut changed = false;
    let min_v = *range.start();
    let max_v = *range.end();
    ui.push_id(id_salt, |ui| {
        egui::Frame::NONE
            .fill(pal.input_bg)
            .corner_radius(8.5)
            .stroke(Stroke::new(0.95_f32, pal.input_border))
            .inner_margin(egui::Margin::symmetric(2, 1))
            .show(ui, |ui| {
                ui.allocate_ui_with_layout(Vec2::new(field_w + 58.0, 28.0),
                    egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    let can_dec = ui.is_enabled() && value.to_f64() > min_v.to_f64() + 1e-6;
                    if stepper_slot_btn(ui, "−", can_dec, pal).clicked() && can_dec {
                        *value = N::from_f64((value.to_f64() - step).max(min_v.to_f64()));
                        changed = true;
                    }
                    paint_stepper_sep(ui, pal);
                    ui.scope(|ui| {
                        configure_inline_number_field_visuals(ui);
                        ui.style_mut().text_styles.insert(
                            egui::TextStyle::Button,
                            sfont_w(TypeRole::Callout, Weight::Medium),
                        );
                        let dv = egui::DragValue::new(value)
                            .range(range)
                            .speed(step)
                            .suffix(suffix)
                            .fixed_decimals(decimals);
                        if ui.add_sized([field_w, 24.0], dv).changed() {
                            changed = true;
                        }
                    });
                    paint_stepper_sep(ui, pal);
                    let can_inc = ui.is_enabled() && value.to_f64() < max_v.to_f64() - 1e-6;
                    if stepper_slot_btn(ui, "+", can_inc, pal).clicked() && can_inc {
                        *value = N::from_f64((value.to_f64() + step).min(max_v.to_f64()));
                        changed = true;
                    }
                });
            });
    });
    changed
}

/// 一体化时刻步进框：`[ − | HH:MM | + ]`，严格保持左提前右推后。
pub fn hhmm_stepper(
    ui: &mut egui::Ui,
    id_salt: impl std::hash::Hash,
    hhmm: &mut String,
    step_mins: i32,
    pal: &SettingsPalette,
) -> bool {
    let mut changed = false;
    ui.push_id(id_salt, |ui| {
        egui::Frame::NONE
            .fill(pal.input_bg)
            .corner_radius(8.5)
            .stroke(Stroke::new(0.95_f32, pal.input_border))
            .inner_margin(egui::Margin::symmetric(2, 1))
            .show(ui, |ui| {
                ui.allocate_ui_with_layout(Vec2::new(112.0, 28.0),
                    egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    let parsed = crate::config::Settings::parse_hhmm(hhmm).map(|m| m as i32);
                    let enabled = ui.is_enabled();
                    if stepper_slot_btn(ui, "−", enabled, pal).clicked() && enabled {
                        let base = parsed.unwrap_or(18 * 60);
                        let next = (base - step_mins).rem_euclid(1440);
                        *hhmm = format!("{:02}:{:02}", next / 60, next % 60);
                        changed = true;
                    }
                    paint_stepper_sep(ui, pal);
                    let edit = egui::TextEdit::singleline(hhmm)
                        .frame(false)
                        .font(sfont_w(TypeRole::Callout, Weight::Medium))
                        .horizontal_align(egui::Align::Center)
                        .hint_text("HH:MM");
                    if ui.add_sized([54.0, 24.0], edit).changed() {
                        changed = true;
                    }
                    paint_stepper_sep(ui, pal);
                    if stepper_slot_btn(ui, "+", enabled, pal).clicked() && enabled {
                        let base = parsed.unwrap_or(18 * 60);
                        let next = (base + step_mins).rem_euclid(1440);
                        *hhmm = format!("{:02}:{:02}", next / 60, next % 60);
                        changed = true;
                    }
                });
            });
    });
    changed
}

/// 在桌面弹出抽屉渲染期间注入舞台清晰度补偿倍率（默认 `1.0`）。
pub fn set_active_drawer_scale(ctx: &egui::Context, scale: f32) {
    ctx.data_mut(|d| d.insert_temp(egui::Id::new("peeko_active_drawer_scale"), scale));
}

#[inline]
pub fn active_drawer_scale(ctx: &egui::Context) -> f32 {
    ctx.data(|d| d.get_temp::<f32>(egui::Id::new("peeko_active_drawer_scale")))
        .unwrap_or(1.0)
        .clamp(0.5, 2.5)
}

/// 精致语义胶囊徽章（用于状态展示、剩余天数、连接提示）。
pub fn status_pill(ui: &mut egui::Ui, text: &str, fg: Color32, bg: Color32) {
    let g = ui
        .painter()
        .layout_no_wrap(text.to_string(), sfont(TypeRole::Caption), fg);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(g.size().x + 15.0, 22.0), Sense::hover());
    if ui.is_rect_visible(rect) {
        let opaque_bg = Color32::from_rgb(bg.r(), bg.g(), bg.b());
        ui.painter().rect_filled(rect, 11.0, bg);
        ui.painter().rect_stroke(
            rect,
            11.0,
            Stroke::new(1.0_f32, mix_rgb(opaque_bg, fg, 0.28)),
            StrokeKind::Inside,
        );
        paint_crisp_galley(ui.painter(), rect.center() - g.size() * 0.5, g, fg);
    }
}

/// 带最大宽度保护的语义胶囊徽章：过长文案自动单行截断为 `…`，绝不撑宽卡片或挤出右侧按钮。
pub fn status_pill_clamped(
    ui: &mut egui::Ui,
    text: &str,
    fg: Color32,
    bg: Color32,
    max_width: f32,
) {
    let cap_w = max_width.max(44.0);
    let font = sfont(TypeRole::Caption);
    let raw = ui.painter().layout_no_wrap(text.to_string(), font.clone(), fg);
    let g = if raw.size().x + 15.0 <= cap_w {
        raw
    } else {
        let mut job = egui::text::LayoutJob::single_section(
            text.to_string(),
            egui::text::TextFormat::simple(font, fg),
        );
        job.wrap.max_width = (cap_w - 15.0).max(20.0);
        job.wrap.max_rows = 1;
        job.wrap.break_anywhere = true;
        job.wrap.overflow_character = Some('…');
        ui.painter().layout_job(job)
    };
    let pill_w = (g.size().x + 15.0).min(cap_w);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(pill_w, 22.0), Sense::hover());
    if ui.is_rect_visible(rect) {
        let opaque_bg = Color32::from_rgb(bg.r(), bg.g(), bg.b());
        ui.painter().rect_filled(rect, 11.0, bg);
        ui.painter().rect_stroke(
            rect,
            11.0,
            Stroke::new(1.0_f32, mix_rgb(opaque_bg, fg, 0.28)),
            StrokeKind::Inside,
        );
        paint_crisp_galley(ui.painter(), rect.center() - g.size() * 0.5, g, fg);
    }
}

/// 适配设置双色主题的轻立体按键（微阴影实体底面 + 悬停微浮起与按压微缩放回弹）。
pub fn themed_chip_button(
    ui: &mut egui::Ui,
    label: &str,
    selected: bool,
    pal: &SettingsPalette,
) -> egui::Response {
    let fg = if selected { pal.caramel } else { pal.text };
    let g = ui.painter().layout_no_wrap(
        label.to_string(),
        sfont_w(
            TypeRole::Callout,
            if selected {
                Weight::Medium
            } else {
                Weight::Regular
            },
        ),
        fg,
    );
    let desired = Vec2::new(g.size().x + 16.0, 27.0);
    let (rect, resp) = ui.allocate_exact_size(desired, Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(
        egui::WidgetType::SelectableLabel, ui.is_enabled(), selected, label,
    ));
    if ui.is_rect_visible(rect) {
        let pressed = resp.is_pointer_button_down_on();
        let (lift, _) = crate::ui::motion::hover_lift_factor(
            ui.ctx(),
            resp.id.with("chip_lift"),
            resp.hovered(),
            pressed,
            false,
        );
        let lifted = crate::ui::motion::apply_hover_lift_rect(rect, lift, 1.3);
        let draw_r = if pressed { lifted.shrink(0.5) } else { lifted };
        let fill = if selected {
            pal.caramel_soft
        } else if pressed {
            pal.control_bg
        } else if resp.hovered() {
            pal.control_hover
        } else {
            pal.input_bg
        };
        if !pressed {
            let sh_a = if resp.hovered() {
                if pal.dark { 42 } else { 18 }
            } else if !selected && !pal.dark {
                10
            } else {
                0
            };
            if sh_a > 0 {
                ui.painter().rect_filled(
                    draw_r.translate(Vec2::new(0.0, 0.9 + lift.max(0.0) * 0.8)),
                    8.0,
                    Color32::from_black_alpha(sh_a),
                );
            }
        }
        ui.painter().rect_filled(draw_r, 8.0, fill);
        let stroke = if resp.has_focus() {
            Stroke::new(1.5_f32, pal.caramel)
        } else if selected {
            Stroke::new(1.2_f32, pal.caramel)
        } else if resp.hovered() {
            Stroke::new(1.0_f32, mix_rgb(pal.input_border, pal.caramel, 0.65))
        } else {
            Stroke::new(1.0_f32, pal.input_border)
        };
        ui.painter()
            .rect_stroke(draw_r, 8.0, stroke, StrokeKind::Inside);
        paint_crisp_galley(ui.painter(), draw_r.center() - g.size() * 0.5, g, fg);
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// 设置中心专属高对比实心主操作胶囊按钮（采用高对比强调底色，确保深浅模式下前景文字均 >= 4.5:1）。
pub fn settings_primary_button(
    ui: &mut egui::Ui,
    label: &str,
    fill_override: Option<Color32>,
    pal: &SettingsPalette,
) -> egui::Response {
    let base_fill = fill_override.unwrap_or(pal.accent_fill);
    let fg = if relative_luminance(base_fill) > 0.40 {
        Color32::from_rgb(20, 22, 28)
    } else {
        Color32::from_rgb(255, 255, 255)
    };
    let g = ui
        .painter()
        .layout_no_wrap(label.to_string(), sfont_w(TypeRole::Callout, Weight::Medium), fg);
    let h = 28.0;
    let r = 8.5;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(g.size().x + 20.0, h), Sense::click());
    if ui.is_rect_visible(rect) {
        let pressed = resp.is_pointer_button_down_on();
        let (lift, _) = crate::ui::motion::hover_lift_factor(
            ui.ctx(),
            resp.id.with("set_primary_lift"),
            resp.hovered(),
            pressed,
            false,
        );
        let lifted = crate::ui::motion::apply_hover_lift_rect(rect, lift, 1.2);
        let draw_r = if pressed { lifted.shrink(0.5) } else { lifted };
        let fill = if pressed {
            Color32::from_rgb(
                (base_fill.r() as f32 * 0.88) as u8,
                (base_fill.g() as f32 * 0.88) as u8,
                (base_fill.b() as f32 * 0.88) as u8,
            )
        } else if resp.hovered() {
            Color32::from_rgb(
                base_fill.r().saturating_add(12),
                base_fill.g().saturating_add(12),
                base_fill.b().saturating_add(12),
            )
        } else {
            base_fill
        };
        if !pressed {
            ui.painter().rect_filled(
                draw_r.translate(Vec2::new(0.0, 1.2)),
                r,
                Color32::from_black_alpha(if pal.dark { 48 } else { 22 }),
            );
        }
        ui.painter().rect_filled(draw_r, r, fill);
        if resp.has_focus() {
            ui.painter().rect_stroke(
                draw_r,
                r,
                Stroke::new(1.4_f32, pal.caramel),
                StrokeKind::Inside,
            );
        }
        paint_crisp_galley(ui.painter(), draw_r.center() - g.size() * 0.5, g, fg);
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// 在选中预览卡右上角绘制高对比实心圆章对勾徽标。
pub fn paint_selection_check_badge(
    painter: &egui::Painter,
    center: Pos2,
    radius: f32,
    accent: Color32,
) {
    let check_fg = if relative_luminance(accent) > 0.45 {
        Color32::from_rgb(20, 22, 28)
    } else {
        Color32::WHITE
    };
    painter.circle_filled(
        center + Vec2::new(0.0, 0.9),
        radius,
        Color32::from_black_alpha(38),
    );
    painter.circle_filled(center, radius, accent);
    let s = radius / 8.0;
    let p0 = center + Vec2::new(-3.3 * s, 0.2 * s);
    let p1 = center + Vec2::new(-0.8 * s, 2.7 * s);
    let p2 = center + Vec2::new(3.6 * s, -2.3 * s);
    let stroke = Stroke::new((1.65 * s).max(1.35), check_fg);
    painter.line_segment([p0, p1], stroke);
    painter.line_segment([p1, p2], stroke);
}

/// 定制高定圆角下拉选择器（彻底替代简陋的原生 `egui::ComboBox`）：
/// 配备 `input_border` 胶囊触发框、翻转矢量箭头、圆角浮层菜单与选中对勾。
pub fn settings_dropdown<T: Clone + PartialEq, S: AsRef<str>>(
    ui: &mut egui::Ui,
    id_salt: impl std::hash::Hash,
    value: &mut T,
    options: &[(T, S)],
    width: f32,
    pal: &SettingsPalette,
) -> bool {
    let mut changed = false;
    let popup_id = ui.make_persistent_id(id_salt).with("dropdown_popup");
    let is_open = ui.memory(|m| m.is_popup_open(popup_id));
    let selected_text = options
        .iter()
        .find(|(opt, _)| opt == value)
        .map(|(_, lbl)| lbl.as_ref())
        .unwrap_or("");

    let h = 28.0;
    let w = width.clamp(92.0, ui.available_width().max(92.0));
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, h), Sense::click());
    if resp.clicked() && ui.is_enabled() {
        ui.memory_mut(|m| m.toggle_popup(popup_id));
    }
    resp.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::ComboBox, ui.is_enabled(), selected_text)
    });

    if ui.is_rect_visible(rect) {
        let hov = resp.hovered() && ui.is_enabled();
        let fill = if is_open || hov {
            pal.control_hover
        } else {
            pal.input_bg
        };
        let border = if is_open || resp.has_focus() {
            Stroke::new(1.25_f32, pal.caramel)
        } else if hov {
            Stroke::new(1.0_f32, mix_rgb(pal.input_border, pal.caramel, 0.65))
        } else {
            Stroke::new(1.0_f32, pal.input_border)
        };
        if !pal.dark && !is_open {
            ui.painter().rect_filled(
                rect.translate(Vec2::new(0.0, 0.9)),
                8.5,
                Color32::from_black_alpha(10),
            );
        }
        ui.painter().rect_filled(rect, 8.5, fill);
        ui.painter()
            .rect_stroke(rect, 8.5, border, StrokeKind::Inside);

        let max_txt_w = (rect.width() - 32.0).max(24.0);
        let mut job = egui::text::LayoutJob::single_section(
            selected_text.to_string(),
            egui::TextFormat {
                font_id: sfont_w(TypeRole::Callout, Weight::Medium),
                color: pal.text,
                ..Default::default()
            },
        );
        job.wrap = egui::text::TextWrapping {
            max_width: max_txt_w,
            max_rows: 1,
            break_anywhere: true,
            overflow_character: Some('…'),
        };
        let g = ui.fonts(|f| f.layout_job(job));
        paint_crisp_galley(
            ui.painter(),
            Pos2::new(rect.left() + 10.5, rect.center().y - g.size().y * 0.5),
            g,
            pal.text,
        );

        let chev_c = Pos2::new(rect.right() - 12.5, rect.center().y);
        let chev_col = if is_open || hov { pal.caramel } else { pal.muted };
        let dy = if is_open { -1.8 } else { 1.8 };
        let s = Stroke::new(1.5_f32, chev_col);
        ui.painter().line_segment(
            [
                Pos2::new(chev_c.x - 3.6, chev_c.y - dy),
                Pos2::new(chev_c.x, chev_c.y + dy),
            ],
            s,
        );
        ui.painter().line_segment(
            [
                Pos2::new(chev_c.x, chev_c.y + dy),
                Pos2::new(chev_c.x + 3.6, chev_c.y - dy),
            ],
            s,
        );
    }

    let menu_w = w.max(148.0);
    egui::popup_below_widget(
        ui,
        popup_id,
        &resp,
        egui::PopupCloseBehavior::CloseOnClick,
        |ui| {
            ui.set_style(settings_scoped_style(ui.ctx().style().as_ref(), pal));
            ui.set_min_width(menu_w);
            ui.set_max_width(menu_w.max(260.0));
            ui.spacing_mut().item_spacing.y = 2.0;
            egui::ScrollArea::vertical()
                .max_height(240.0)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    for (opt, label) in options {
                        let lbl = label.as_ref();
                        let active = opt == value;
                        let g = ui.painter().layout_no_wrap(
                            lbl.to_string(),
                            sfont_w(
                                TypeRole::Callout,
                                if active {
                                    Weight::Medium
                                } else {
                                    Weight::Regular
                                },
                            ),
                            if active { pal.caramel } else { pal.text },
                        );
                        let row_w = ui.available_width().max(g.size().x + 34.0);
                        let (r_item, r_resp) =
                            ui.allocate_exact_size(Vec2::new(row_w, 28.0), Sense::click());
                        if ui.is_rect_visible(r_item) {
                            if active {
                                ui.painter().rect_filled(r_item, 6.5, pal.caramel_soft);
                            } else if r_resp.hovered() {
                                ui.painter().rect_filled(r_item, 6.5, pal.control_hover);
                            }
                            paint_crisp_galley(
                                ui.painter(),
                                Pos2::new(
                                    r_item.left() + 10.0,
                                    r_item.center().y - g.size().y * 0.5,
                                ),
                                g,
                                if active { pal.caramel } else { pal.text },
                            );
                            if active {
                                let ck = Pos2::new(r_item.right() - 12.0, r_item.center().y);
                                let st = Stroke::new(1.6_f32, pal.caramel);
                                ui.painter().line_segment(
                                    [ck + Vec2::new(-3.5, 0.2), ck + Vec2::new(-1.0, 2.7)],
                                    st,
                                );
                                ui.painter().line_segment(
                                    [ck + Vec2::new(-1.0, 2.7), ck + Vec2::new(3.5, -2.4)],
                                    st,
                                );
                            }
                        }
                        if r_resp
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                            && !active
                        {
                            *value = opt.clone();
                            changed = true;
                        }
                    }
                });
        },
    );

    if ui.is_enabled() {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    };
    changed
}

/// 主操作按钮（Apple Liquid Glass 顺滑微渐变胶囊：实色基底确保高对比与几何校验，
/// 顶部叠加无缝平滑顶点渐变高光与纤细内折射亮边，彻底杜绝生硬半截色块）。
pub fn pill_action_button(
    ui: &mut egui::Ui,
    label: &str,
    fill: Color32,
    text_color: Color32,
) -> egui::Response {
    let s = active_drawer_scale(ui.ctx());
    let effective_fg = if relative_luminance(fill) > 0.42 && relative_luminance(text_color) > 0.70 {
        Color32::from_rgb(24, 20, 18)
    } else {
        text_color
    };
    let galley = ui.painter().layout_no_wrap(
        label.to_string(),
        tfont_w(Surface::Stage, TypeRole::Body, Weight::Medium, s),
        effective_fg,
    );
    let h = 25.0 * s;
    let r = h * 0.5;
    let desired = Vec2::new(galley.size().x + 18.0 * s, h);
    let (rect, resp) = ui.allocate_exact_size(desired, egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let pressed = resp.is_pointer_button_down_on();
        let (lift, _) = crate::ui::motion::hover_lift_factor(
            ui.ctx(),
            resp.id.with("pill_lift"),
            resp.hovered(),
            pressed,
            false,
        );
        let lifted = crate::ui::motion::apply_hover_lift_rect(rect, lift, 1.3 * s);
        let draw_r = if pressed { lifted.shrink(0.5 * s) } else { lifted };
        let bg = if pressed {
            Color32::from_rgb(
                (fill.r() as f32 * 0.88).round() as u8,
                (fill.g() as f32 * 0.88).round() as u8,
                (fill.b() as f32 * 0.88).round() as u8,
            )
        } else if resp.hovered() {
            Color32::from_rgb(
                fill.r().saturating_add(14),
                fill.g().saturating_add(14),
                fill.b().saturating_add(14),
            )
        } else {
            Color32::from_rgb(fill.r(), fill.g(), fill.b())
        };
        if !pressed {
            ui.painter().rect_filled(
                draw_r.translate(Vec2::new(0.0, (1.2 + lift.max(0.0) * 0.6) * s)),
                r,
                Color32::from_black_alpha(28),
            );
        }
        // 纯净抗锯齿实色饱和基底（a == 255，零半透明白边与零多边形锯齿噪点）
        ui.painter().rect_filled(draw_r, r, bg);
        if resp.has_focus() {
            ui.painter().rect_stroke(
                draw_r,
                r,
                Stroke::new((1.2 * s).max(1.0), active_desktop_skin(ui.ctx()).caramel),
                StrokeKind::Inside,
            );
        }
        paint_crisp_galley(
            ui.painter(),
            draw_r.center() - galley.mesh_bounds.center().to_vec2(),
            galley,
            effective_fg,
        );
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// 纯净同源纸墨胶囊按键（使用当前主题同源中性胶囊底色配墨色文字，零异色描边干扰）。
pub fn chip_button(ui: &mut egui::Ui, label: &str, selected: bool) -> egui::Response {
    let s = active_drawer_scale(ui.ctx());
    let skin = active_desktop_skin(ui.ctx());
    let fg = skin.text_primary;
    let galley = ui.painter().layout_no_wrap(
        label.to_string(),
        tfont_w(Surface::Stage, TypeRole::Callout, Weight::Medium, s),
        fg,
    );
    let h = 23.0 * s;
    let r = h * 0.5;
    let desired = Vec2::new(galley.size().x + 15.0 * s, h);
    let (rect, resp) = ui.allocate_exact_size(desired, egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let pressed = resp.is_pointer_button_down_on();
        let draw_r = if pressed { rect.shrink(0.5 * s) } else { rect };
        let fill = if selected {
            skin.selected_pill
        } else if pressed || resp.hovered() {
            skin.neutral_chip_hover
        } else {
            skin.neutral_chip
        };
        ui.painter().rect_filled(draw_r, r, fill);
        if resp.has_focus() {
            ui.painter().rect_stroke(
                draw_r,
                r,
                Stroke::new((1.2 * s).max(1.0), skin.caramel),
                StrokeKind::Inside,
            );
        } else if selected {
            ui.painter().rect_stroke(
                draw_r,
                r,
                Stroke::new((1.0 * s).max(1.0), skin.selected_pill_border),
                StrokeKind::Inside,
            );
        }
        paint_crisp_galley(
            ui.painter(),
            draw_r.center() - galley.mesh_bounds.center().to_vec2(),
            galley,
            fg,
        );
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}
