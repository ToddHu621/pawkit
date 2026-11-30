//! 外部插件声明式组件树（`pawkit_core::WidgetTree`）通用渲染器。
//!
//! 严格遵循桌面面板视觉规范：
//! - 全量使用当前 `DesktopSkinPalette` 色板与 WCAG 对比度守卫；
//! - 卡片边框采用 `>= 1.0px` 不透明描边，实体/柔彩操作按钮采用零描边（`Stroke::NONE`）；
//! - 零悬浮文字气泡依赖，所有动作统一经 `StageCommand::InvokePluginAction` 回传微内核调度器。

use crate::ui::island_paint::paint_progress_ring;
use crate::ui::stage_view::StageCommand;
use crate::ui::theme::{
    ensure_contrast_over, mix_rgb, paint_crisp_galley, tfont, tfont_w, DesktopSkinPalette,
    Surface, TypeRole, Weight,
};
use eframe::egui::{self, Color32, CursorIcon, Rect, RichText, Sense, Stroke, Vec2};
use pawkit_core::{WidgetNode, WidgetTone, WidgetTree};
use std::f32::consts::{FRAC_PI_2, TAU};

#[inline]
fn opaque(c: Color32) -> Color32 {
    Color32::from_rgb(c.r(), c.g(), c.b())
}

fn tone_colors(skin: &DesktopSkinPalette, tone: WidgetTone) -> (Color32, Color32) {
    match tone {
        WidgetTone::Neutral => (skin.text_primary, opaque(skin.stage_card)),
        WidgetTone::Accent => (skin.caramel, opaque(skin.caramel_soft)),
        WidgetTone::Sage => (skin.sage, opaque(skin.sage_soft)),
        WidgetTone::Sapphire => (skin.sapphire, opaque(skin.sapphire_soft)),
        WidgetTone::Coral => (skin.coral, opaque(skin.coral_soft)),
        WidgetTone::Muted => (skin.text_muted, opaque(skin.stage_card_soft)),
    }
}

fn opaque_card_border(skin: &DesktopSkinPalette, fill: Color32) -> Color32 {
    let solid_fill = opaque(fill);
    if skin.stage_border.a() == 255 {
        skin.stage_border
    } else if skin.stage_border.a() == 0 {
        mix_rgb(solid_fill, skin.text_muted, 0.24)
    } else {
        mix_rgb(
            solid_fill,
            opaque(skin.stage_border),
            f32::from(skin.stage_border.a()) / 255.0,
        )
    }
}

fn render_badge_pill(
    ui: &mut egui::Ui,
    skin: &DesktopSkinPalette,
    label: &str,
    tone: WidgetTone,
    s: f32,
) {
    let (accent, soft) = tone_colors(skin, tone);
    let bg = if matches!(tone, WidgetTone::Neutral | WidgetTone::Muted) {
        opaque(skin.neutral_chip)
    } else {
        soft
    };
    let fg = ensure_contrast_over(
        if matches!(tone, WidgetTone::Neutral) {
            skin.text_secondary
        } else {
            accent
        },
        bg,
        4.5,
    );
    let g = ui
        .painter()
        .layout_no_wrap(label.to_owned(), tfont(Surface::Panel, TypeRole::Caption, s), fg);
    let h = 17.5 * s;
    let w = g.size().x + 10.0 * s;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, h), Sense::hover());
    if ui.is_rect_visible(rect) {
        ui.painter().rect_filled(rect, h * 0.5, bg);
        paint_crisp_galley(
            ui.painter(),
            rect.center() - g.mesh_bounds.center().to_vec2(),
            g,
            fg,
        );
    }
}

/// 零描边实体/柔彩胶囊按钮（`Stroke::NONE`），满足 WCAG >= 4.5:1 对比度。
fn render_pill_button(
    ui: &mut egui::Ui,
    skin: &DesktopSkinPalette,
    label: &str,
    tone: WidgetTone,
    compact: bool,
    s: f32,
) -> egui::Response {
    let (base_bg, fg) = match tone {
        WidgetTone::Accent | WidgetTone::Sage | WidgetTone::Sapphire | WidgetTone::Coral => {
            let (accent, _) = tone_colors(skin, tone);
            skin.primary_action_colors(accent)
        }
        WidgetTone::Neutral => {
            let bg = opaque(skin.neutral_chip);
            (bg, ensure_contrast_over(skin.text_primary, bg, 4.5))
        }
        WidgetTone::Muted => {
            let bg = opaque(skin.neutral_chip);
            (bg, ensure_contrast_over(skin.text_secondary, bg, 4.5))
        }
    };
    let btn_font = if compact {
        tfont(Surface::Panel, TypeRole::Caption, s)
    } else {
        tfont_w(Surface::Panel, TypeRole::Callout, Weight::Medium, s)
    };
    let g = ui.painter().layout_no_wrap(label.to_owned(), btn_font, fg);
    let h = if compact { 20.5 * s } else { 24.5 * s };
    let pad_x = if compact { 11.0 * s } else { 16.0 * s };
    let min_w = if compact { 36.0 * s } else { 52.0 * s };
    let w = (g.size().x + pad_x).max(min_w);

    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, h), Sense::click());
    resp.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), label)
    });
    if ui.is_rect_visible(rect) {
        let pressed = resp.is_pointer_button_down_on();
        let draw_r = if pressed {
            rect.shrink(0.45 * s)
        } else {
            rect
        };
        let fill = if pressed {
            mix_rgb(
                base_bg,
                if skin.is_dark {
                    Color32::WHITE
                } else {
                    Color32::BLACK
                },
                0.14,
            )
        } else if resp.hovered() {
            if matches!(tone, WidgetTone::Neutral | WidgetTone::Muted) {
                opaque(skin.neutral_chip_hover)
            } else {
                mix_rgb(
                    base_bg,
                    if skin.is_dark {
                        Color32::WHITE
                    } else {
                        Color32::BLACK
                    },
                    0.08,
                )
            }
        } else {
            base_bg
        };
        ui.painter().rect_filled(draw_r, draw_r.height() * 0.5, fill);
        let text_col = ensure_contrast_over(fg, fill, 4.5);
        paint_crisp_galley(
            ui.painter(),
            draw_r.center() - g.mesh_bounds.center().to_vec2(),
            g,
            text_col,
        );
    }
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

fn render_split_line(
    ui: &mut egui::Ui,
    width: f32,
    height: f32,
    left: impl FnOnce(&mut egui::Ui),
    right: impl FnOnce(&mut egui::Ui),
) {
    let w = width.max(24.0);
    ui.allocate_ui_with_layout(
        Vec2::new(w, height),
        egui::Layout::right_to_left(egui::Align::Center),
        |ui| {
            ui.set_max_width(w);
            right(ui);
            let rem = ui.available_width().max(12.0);
            ui.allocate_ui_with_layout(
                Vec2::new(rem, height),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.set_max_width(rem);
                    ui.set_max_height(height);
                    let clip = ui.available_rect_before_wrap().intersect(ui.clip_rect());
                    ui.set_clip_rect(clip);
                    left(ui);
                },
            );
        },
    );
}

fn render_empty_state(ui: &mut egui::Ui, skin: &DesktopSkinPalette, status_text: &str, s: f32) {
    let avail_w = ui.available_width().max(80.0);
    let pad_x = (10.0 * s).round().clamp(4.0, 24.0) as i8;
    let pad_y = (10.0 * s).round().clamp(4.0, 24.0) as i8;
    let fill = opaque(skin.stage_card_soft);
    let border = opaque_card_border(skin, fill);
    let msg = if status_text.trim().is_empty() {
        "插件等待数据更新…"
    } else {
        status_text.trim()
    };
    egui::Frame::NONE
        .fill(fill)
        .stroke(Stroke::new((1.0 * s).max(1.0), border))
        .corner_radius(10.0 * s)
        .inner_margin(egui::Margin::symmetric(pad_x, pad_y))
        .show(ui, |ui| {
            ui.set_width((avail_w - f32::from(pad_x) * 2.0).max(60.0));
            ui.add(
                egui::Label::new(
                    RichText::new(msg)
                        .font(tfont(Surface::Panel, TypeRole::Callout, s))
                        .color(ensure_contrast_over(skin.text_secondary, fill, 4.5)),
                )
                .wrap(),
            );
        });
}

/// 将插件声明式 `WidgetTree` 渲染为桌面面板内容，并把用户交互动作写入 `commands`。
pub(crate) fn render_plugin_widget_tree(
    ui: &mut egui::Ui,
    skin: &DesktopSkinPalette,
    plugin_id: &str,
    tree: &WidgetTree,
    status_text: &str,
    scale: f32,
    commands: &mut Vec<StageCommand>,
) {
    let s = scale.clamp(0.65, 1.8);
    let avail_w = ui.available_width().max(120.0);
    ui.spacing_mut().item_spacing.y = 5.0 * s;

    if let Some(sub) = tree.subtitle.as_deref().filter(|t| !t.trim().is_empty()) {
        ui.add(
            egui::Label::new(
                RichText::new(sub)
                    .font(tfont(Surface::Panel, TypeRole::Footnote, s))
                    .color(skin.text_muted),
            )
            .truncate(),
        );
    }

    if tree.nodes.is_empty() {
        render_empty_state(ui, skin, status_text, s);
        return;
    }

    let stroke_w = (1.0 * s).max(1.0);
    let pad_x = (9.0 * s).round().clamp(4.0, 22.0) as i8;
    let pad_y = (6.5 * s).round().clamp(3.0, 18.0) as i8;

    for (idx, node) in tree.nodes.iter().enumerate() {
        ui.push_id((plugin_id, idx), |ui| match node {
            WidgetNode::Header { text, subtitle } => {
                ui.add(
                    egui::Label::new(
                        RichText::new(text)
                            .font(tfont_w(Surface::Panel, TypeRole::Headline, Weight::Bold, s))
                            .color(skin.text_primary),
                    )
                    .wrap(),
                );
                if let Some(sub) = subtitle.as_deref().filter(|t| !t.trim().is_empty()) {
                    ui.add(
                        egui::Label::new(
                            RichText::new(sub)
                                .font(tfont(Surface::Panel, TypeRole::Footnote, s))
                                .color(skin.text_muted),
                        )
                        .wrap(),
                    );
                }
            }
            WidgetNode::Banner { text, tone } => {
                let (accent, soft) = tone_colors(skin, *tone);
                let fill = soft;
                let accent_ink = ensure_contrast_over(accent, fill, 4.5);
                let border = if matches!(tone, WidgetTone::Neutral | WidgetTone::Muted) {
                    opaque_card_border(skin, fill)
                } else {
                    mix_rgb(fill, accent_ink, 0.34)
                };
                let text_col = ensure_contrast_over(skin.text_primary, fill, 4.5);
                let frame = egui::Frame::NONE
                    .fill(fill)
                    .stroke(Stroke::new(stroke_w, border))
                    .corner_radius(9.0 * s)
                    .inner_margin(egui::Margin::symmetric(pad_x, pad_y));
                let inner_w = (avail_w - f32::from(pad_x) * 2.0).max(60.0);
                frame.show(ui, |ui| {
                    ui.set_width(inner_w);
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.5 * s;
                        if !matches!(tone, WidgetTone::Neutral) {
                            let (bar_r, _) =
                                ui.allocate_exact_size(Vec2::new(3.0 * s, 14.0 * s), Sense::hover());
                            ui.painter().rect_filled(bar_r, 1.5 * s, accent_ink);
                        }
                        ui.add(
                            egui::Label::new(
                                RichText::new(text)
                                    .font(tfont(Surface::Panel, TypeRole::Callout, s))
                                    .color(text_col),
                            )
                            .wrap(),
                        );
                    });
                });
            }
            WidgetNode::KeyValue { label, value, tone } => {
                let value_col = match tone {
                    WidgetTone::Neutral => skin.text_primary,
                    WidgetTone::Muted => skin.text_secondary,
                    _ => ensure_contrast_over(tone_colors(skin, *tone).0, skin.surface, 4.5),
                };
                render_split_line(
                    ui,
                    avail_w,
                    19.5 * s,
                    |ui| {
                        ui.add(
                            egui::Label::new(
                                RichText::new(label)
                                    .font(tfont(Surface::Panel, TypeRole::Callout, s))
                                    .color(skin.text_muted),
                            )
                            .truncate(),
                        );
                    },
                    |ui| {
                        ui.add(
                            egui::Label::new(
                                RichText::new(value)
                                    .font(tfont_w(Surface::Panel, TypeRole::Callout, Weight::Medium, s))
                                    .color(value_col),
                            )
                            .truncate(),
                        );
                    },
                );
            }
            WidgetNode::ProgressBar {
                label,
                fraction,
                detail,
                tone,
            } => {
                let frac = fraction.clamp(0.0, 1.0);
                let pct_fallback = format!("{}%", (frac * 100.0).round() as u32);
                let detail_str = detail
                    .as_deref()
                    .filter(|d| !d.trim().is_empty())
                    .unwrap_or(pct_fallback.as_str());
                let raw_accent = match tone {
                    WidgetTone::Neutral => skin.caramel,
                    _ => tone_colors(skin, *tone).0,
                };
                let bar_col = ensure_contrast_over(raw_accent, skin.surface, 3.0);
                let track_col = opaque(skin.rail_track);

                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 3.5 * s;
                    render_split_line(
                        ui,
                        avail_w,
                        17.5 * s,
                        |ui| {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(label)
                                        .font(tfont_w(Surface::Panel, TypeRole::Callout, Weight::Medium, s))
                                        .color(skin.text_primary),
                                )
                                .truncate(),
                            );
                        },
                        |ui| {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(detail_str)
                                        .font(tfont(Surface::Panel, TypeRole::Footnote, s))
                                        .color(skin.text_secondary),
                                )
                                .truncate(),
                            );
                        },
                    );
                    let track_h = (6.5 * s).max(5.0);
                    let (track_r, _) =
                        ui.allocate_exact_size(Vec2::new(avail_w, track_h), Sense::hover());
                    if ui.is_rect_visible(track_r) {
                        let rad = track_h * 0.5;
                        ui.painter().rect_filled(track_r, rad, track_col);
                        if frac > 0.004 {
                            let fill_w = (track_r.width() * frac).clamp(track_h, track_r.width());
                            let fill_r = Rect::from_min_size(track_r.min, Vec2::new(fill_w, track_h));
                            ui.painter().rect_filled(fill_r, rad, bar_col);
                        }
                    }
                });
            }
            WidgetNode::MetricRing {
                label,
                value,
                fraction,
                detail,
                tone,
            } => {
                let frac = fraction.clamp(0.0, 1.0);
                let fill = opaque(skin.stage_card);
                let border = opaque_card_border(skin, fill);
                let raw_accent = match tone {
                    WidgetTone::Neutral => skin.caramel,
                    _ => tone_colors(skin, *tone).0,
                };
                let ring_col = ensure_contrast_over(raw_accent, fill, 3.2);
                let track_col = opaque(skin.rail_track);
                let inner_w = (avail_w - f32::from(pad_x) * 2.0).max(80.0);

                egui::Frame::NONE
                    .fill(fill)
                    .stroke(Stroke::new(stroke_w, border))
                    .corner_radius(10.0 * s)
                    .inner_margin(egui::Margin::symmetric(pad_x, pad_y))
                    .show(ui, |ui| {
                        ui.set_width(inner_w);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 10.0 * s;
                            let ring_box = 44.0 * s;
                            let (ring_r, _) =
                                ui.allocate_exact_size(Vec2::splat(ring_box), Sense::hover());
                            if ui.is_rect_visible(ring_r) {
                                paint_progress_ring(
                                    ui.painter(),
                                    ring_r.center(),
                                    17.5 * s,
                                    (3.6 * s).max(2.0),
                                    -FRAC_PI_2,
                                    TAU,
                                    frac,
                                    track_col,
                                    ring_col,
                                    ring_col,
                                    0.0,
                                );
                                let val_ink = ensure_contrast_over(skin.text_primary, fill, 4.5);
                                let mut job = egui::text::LayoutJob::simple(
                                    value.clone(),
                                    tfont(Surface::Panel, TypeRole::Caption, s),
                                    val_ink,
                                    28.0 * s,
                                );
                                job.wrap.max_rows = 1;
                                job.wrap.break_anywhere = true;
                                let g = ui.painter().layout_job(job);
                                paint_crisp_galley(
                                    ui.painter(),
                                    ring_r.center() - g.mesh_bounds.center().to_vec2(),
                                    g,
                                    val_ink,
                                );
                            }
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 2.0 * s;
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(label)
                                            .font(tfont_w(Surface::Panel, TypeRole::Body, Weight::Medium, s))
                                            .color(ensure_contrast_over(skin.text_primary, fill, 4.5)),
                                    )
                                    .truncate(),
                                );
                                if let Some(det) = detail.as_deref().filter(|d| !d.trim().is_empty())
                                {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(det)
                                                .font(tfont(Surface::Panel, TypeRole::Footnote, s))
                                                .color(ensure_contrast_over(
                                                    skin.text_secondary,
                                                    fill,
                                                    4.5,
                                                )),
                                        )
                                        .wrap(),
                                    );
                                }
                            });
                        });
                    });
            }
            WidgetNode::ListItem {
                title,
                subtitle,
                badge,
                action_id,
                action_label,
                tone,
            } => {
                let fill = opaque(skin.stage_card);
                let border = opaque_card_border(skin, fill);
                let inner_w = (avail_w - f32::from(pad_x) * 2.0).max(80.0);
                let sub_text = subtitle.as_deref().filter(|t| !t.trim().is_empty());
                let badge_text = badge.as_deref().filter(|b| !b.trim().is_empty());
                let act_id = action_id.as_deref().filter(|a| !a.trim().is_empty());
                let row_h = if sub_text.is_some() {
                    33.0 * s
                } else {
                    22.5 * s
                };

                egui::Frame::NONE
                    .fill(fill)
                    .stroke(Stroke::new(stroke_w, border))
                    .corner_radius(9.0 * s)
                    .inner_margin(egui::Margin::symmetric(pad_x, pad_y))
                    .show(ui, |ui| {
                        ui.set_width(inner_w);
                        ui.allocate_ui_with_layout(
                            Vec2::new(inner_w, row_h),
                            egui::Layout::right_to_left(egui::Align::Center),
                            |ui| {
                                ui.set_max_width(inner_w);
                                ui.spacing_mut().item_spacing.x = 5.0 * s;
                                if let Some(aid) = act_id {
                                    let btn_lbl = action_label
                                        .as_deref()
                                        .filter(|l| !l.trim().is_empty())
                                        .unwrap_or("执行");
                                    if render_pill_button(ui, skin, btn_lbl, *tone, true, s)
                                        .clicked()
                                    {
                                        commands.push(StageCommand::InvokePluginAction {
                                            plugin_id: plugin_id.to_owned(),
                                            action_id: aid.to_owned(),
                                            payload: None,
                                        });
                                    }
                                }
                                if let Some(b) = badge_text {
                                    render_badge_pill(ui, skin, b, *tone, s);
                                }
                                let left_w = ui.available_width().max(24.0);
                                let left_layout = if sub_text.is_some() {
                                    egui::Layout::top_down(egui::Align::Min)
                                } else {
                                    egui::Layout::left_to_right(egui::Align::Center)
                                };
                                ui.allocate_ui_with_layout(
                                    Vec2::new(left_w, row_h),
                                    left_layout,
                                    |ui| {
                                        ui.set_max_width(left_w);
                                        ui.spacing_mut().item_spacing.y = 1.5 * s;
                                        let clip =
                                            ui.available_rect_before_wrap().intersect(ui.clip_rect());
                                        ui.set_clip_rect(clip);
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(title)
                                                    .font(tfont_w(Surface::Panel, TypeRole::Callout, Weight::Medium, s))
                                                    .color(ensure_contrast_over(
                                                        skin.text_primary,
                                                        fill,
                                                        4.5,
                                                    )),
                                            )
                                            .truncate(),
                                        );
                                        if let Some(sub) = sub_text {
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(sub)
                                                        .font(tfont(Surface::Panel, TypeRole::Footnote, s))
                                                        .color(ensure_contrast_over(
                                                            skin.text_muted,
                                                            fill,
                                                            4.5,
                                                        )),
                                                )
                                                .truncate(),
                                            );
                                        }
                                    },
                                );
                            },
                        );
                    });
            }
            WidgetNode::Button {
                label,
                action_id,
                payload,
                tone,
            } => {
                ui.horizontal(|ui| {
                    if render_pill_button(ui, skin, label, *tone, false, s).clicked() {
                        commands.push(StageCommand::InvokePluginAction {
                            plugin_id: plugin_id.to_owned(),
                            action_id: action_id.clone(),
                            payload: payload.clone(),
                        });
                    }
                });
            }
            WidgetNode::Spacer { height } => {
                ui.add_space(height.clamp(2.0, 24.0) * s);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::Pos2;

    fn find_text_center(shape: &egui::Shape, target: &str) -> Option<Pos2> {
        match shape {
            egui::Shape::Text(text) if text.galley.text() == target => {
                Some(text.pos + text.galley.size() * 0.5)
            }
            egui::Shape::Vec(list) => list.iter().find_map(|s| find_text_center(s, target)),
            _ => None,
        }
    }

    #[test]
    fn renders_all_eight_widget_nodes_and_dispatches_plugin_actions() {
        let ctx = egui::Context::default();
        crate::ui::theme::install_fonts_and_theme(&ctx);
        let skin = DesktopSkinPalette::classic_black();
        let tree = WidgetTree {
            title: "健康插件".into(),
            subtitle: Some("实时遥测".into()),
            nodes: vec![
                WidgetNode::Header {
                    text: "今日摘要".into(),
                    subtitle: Some("自动刷新".into()),
                },
                WidgetNode::Banner {
                    text: "一切运转正常".into(),
                    tone: WidgetTone::Sage,
                },
                WidgetNode::KeyValue {
                    label: "连接状态".into(),
                    value: "在线".into(),
                    tone: WidgetTone::Sapphire,
                },
                WidgetNode::ProgressBar {
                    label: "完成度".into(),
                    fraction: 0.75,
                    detail: Some("3 / 4".into()),
                    tone: WidgetTone::Accent,
                },
                WidgetNode::MetricRing {
                    label: "专注指数".into(),
                    value: "88%".into(),
                    fraction: 0.88,
                    detail: Some("高于昨日".into()),
                    tone: WidgetTone::Accent,
                },
                WidgetNode::ListItem {
                    title: "喝一杯温水".into(),
                    subtitle: Some("建议 250ml".into()),
                    badge: Some("待处理".into()),
                    action_id: Some("complete_item".into()),
                    action_label: Some("打卡".into()),
                    tone: WidgetTone::Coral,
                },
                WidgetNode::Spacer { height: 6.0 },
                WidgetNode::Button {
                    label: "立即同步".into(),
                    action_id: "sync_now".into(),
                    payload: Some("force".into()),
                    tone: WidgetTone::Accent,
                },
            ],
        };

        let bounds = Rect::from_min_size(Pos2::ZERO, Vec2::new(380.0, 520.0));
        let run_frame = |events| {
            let mut cmds = Vec::new();
            let out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(bounds),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        render_plugin_widget_tree(
                            ui,
                            &skin,
                            "demo-plugin",
                            &tree,
                            "运行中",
                            1.0,
                            &mut cmds,
                        );
                    });
                },
            );
            (out.shapes, cmds)
        };

        let _ = run_frame(vec![]);
        let (shapes, _) = run_frame(vec![]);
        let sync_pos = shapes
            .iter()
            .find_map(|cs| find_text_center(&cs.shape, "立即同步"))
            .expect("Button label should be rendered");
        let item_btn_pos = shapes
            .iter()
            .find_map(|cs| find_text_center(&cs.shape, "打卡"))
            .expect("ListItem action button should be rendered");

        // 点击 Button 应发出带 payload 的 InvokePluginAction
        let mut emitted = Vec::new();
        for pressed in [true, false] {
            let (_, cmds) = run_frame(vec![
                egui::Event::PointerMoved(sync_pos),
                egui::Event::PointerButton {
                    pos: sync_pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ]);
            emitted.extend(cmds);
        }
        assert!(matches!(
            emitted.as_slice(),
            [StageCommand::InvokePluginAction { plugin_id, action_id, payload }]
                if plugin_id == "demo-plugin"
                    && action_id == "sync_now"
                    && payload.as_deref() == Some("force")
        ));

        // 点击 ListItem 动作按钮应发出 InvokePluginAction
        let mut item_emitted = Vec::new();
        for pressed in [true, false] {
            let (_, cmds) = run_frame(vec![
                egui::Event::PointerMoved(item_btn_pos),
                egui::Event::PointerButton {
                    pos: item_btn_pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ]);
            item_emitted.extend(cmds);
        }
        assert!(matches!(
            item_emitted.as_slice(),
            [StageCommand::InvokePluginAction { plugin_id, action_id, payload }]
                if plugin_id == "demo-plugin"
                    && action_id == "complete_item"
                    && payload.is_none()
        ));
    }

    #[test]
    fn empty_widget_tree_renders_status_or_default_placeholder() {
        let ctx = egui::Context::default();
        crate::ui::theme::install_fonts_and_theme(&ctx);
        let skin = DesktopSkinPalette::warm_porcelain();
        let empty = WidgetTree {
            title: "空面板".into(),
            subtitle: None,
            nodes: Vec::new(),
        };
        let bounds = Rect::from_min_size(Pos2::ZERO, Vec2::new(360.0, 200.0));

        for (status, expected) in [("", "插件等待数据更新…"), ("正在拉取远端状态", "正在拉取远端状态")]
        {
            let mut cmds = Vec::new();
            let out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(bounds),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        render_plugin_widget_tree(
                            ui, &skin, "empty-plug", &empty, status, 1.0, &mut cmds,
                        );
                    });
                },
            );
            assert!(
                out.shapes
                    .iter()
                    .any(|cs| find_text_center(&cs.shape, expected).is_some()),
                "应渲染占位文案: {expected}"
            );
            assert!(cmds.is_empty());
        }
    }
}
