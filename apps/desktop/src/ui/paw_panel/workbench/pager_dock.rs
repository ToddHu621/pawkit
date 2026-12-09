//! 面板两侧圆形翻页箭头、底部单色微图标 Dock 栏与百宝袋排版辅助函数。

use super::super::*;
use super::{VisualPage, WorkbenchPageSlot};
use crate::ui::island_paint::paint_chevron_btn;
use crate::ui::theme::tfont_w;

impl PawPanelState {
    /// 渲染面板两侧圆形翻页箭头 `<` `>`、底部弹簧居中页码豆与顶/底滚轮顺滑切页。
    #[allow(clippy::too_many_arguments)]
    pub(in crate::ui::paw_panel) fn render_workbench_pager_chrome(
        &mut self,
        ui: &mut egui::Ui,
        panel_rect: Rect,
        top_hdr_bottom_y: f32,
        _enabled_tabs: &[PawTab],
        visual_pages: &[VisualPage],
        active_ai_provider: Option<crate::assist::ai_quota::AiProvider>,
        panel_interactive: bool,
        reduce_motion: bool,
        d_s: f32,
        out: &mut PawFrameOutput,
    ) -> (Vec<Rect>, Option<Rect>) {
        let mut side_chevron_rects = Vec::with_capacity(2);
        let mut slots = Vec::with_capacity(visual_pages.len() + self.plugin_panels.len());
        for vp in visual_pages {
            slots.push(WorkbenchPageSlot::Builtin(vp.representative));
        }
        for snap in &self.plugin_panels {
            slots.push(WorkbenchPageSlot::Plugin {
                id: snap.plugin_id.clone(),
                name: snap.name.clone(),
            });
        }
        if self.reminders_page_open || slots.len() <= 1 {
            return (side_chevron_rects, None);
        }

        let ctx = ui.ctx().clone();
        let skin = active_desktop_skin(&ctx);
        let active_idx = self.active_workbench_slot_index(&slots);
        let mut target_slot: Option<WorkbenchPageSlot> = None;

        // 1. 左右两侧圆形翻页箭头 `<` `>`
        let panel_w = panel_rect.width();
        let chevron_cx = if panel_w >= 380.0 {
            18.0 * d_s
        } else {
            13.0 * d_s
        };
        let chev_r = if panel_w >= 380.0 { 9.0 * d_s } else { 8.0 * d_s };
        let chev_y = (panel_rect.top() + 86.0 * d_s)
            .max(top_hdr_bottom_y + 16.0 * d_s)
            .min(panel_rect.bottom() - 32.0 * d_s);
        let hit_size = Vec2::new(24.0 * d_s, 28.0 * d_s);

        let left_c = Pos2::new(panel_rect.left() + chevron_cx, chev_y);
        let right_c = Pos2::new(panel_rect.right() - chevron_cx, chev_y);
        let left_hit = Rect::from_center_size(left_c, hit_size);
        let right_hit = Rect::from_center_size(right_c, hit_size);

        let sense = if panel_interactive {
            Sense::click()
        } else {
            Sense::hover()
        };
        let left_resp = ui
            .interact(left_hit, ui.id().with("peeko_pager_chev_left"), sense)
            .on_hover_cursor(CursorIcon::PointingHand);
        left_resp.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::Button, panel_interactive, "上一页")
        });
        let right_resp = ui
            .interact(right_hit, ui.id().with("peeko_pager_chev_right"), sense)
            .on_hover_cursor(CursorIcon::PointingHand);
        right_resp.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::Button, panel_interactive, "下一页")
        });

        let anim_hv = if reduce_motion { 0.0 } else { 0.12 };
        let anim_pr = if reduce_motion { 0.0 } else { 0.08 };
        let lh = ctx.animate_bool_with_time(left_resp.id.with("hv"), left_resp.hovered(), anim_hv);
        let lp = ctx.animate_bool_with_time(
            left_resp.id.with("pr"),
            left_resp.is_pointer_button_down_on(),
            anim_pr,
        );
        let rh =
            ctx.animate_bool_with_time(right_resp.id.with("hv"), right_resp.hovered(), anim_hv);
        let rp = ctx.animate_bool_with_time(
            right_resp.id.with("pr"),
            right_resp.is_pointer_button_down_on(),
            anim_pr,
        );

        paint_chevron_btn(ui.painter(), left_c, chev_r, -1.0, lh, lp, &skin, d_s);
        paint_chevron_btn(ui.painter(), right_c, chev_r, 1.0, rh, rp, &skin, d_s);

        if panel_interactive && left_resp.clicked() {
            let prev = (active_idx + slots.len() - 1) % slots.len();
            target_slot = slots.get(prev).cloned();
        } else if panel_interactive && right_resp.clicked() {
            let next = (active_idx + 1) % slots.len();
            target_slot = slots.get(next).cloned();
        }
        side_chevron_rects.push(left_hit);
        side_chevron_rects.push(right_hit);

        // 2. 底部居中极简单色微图标 Dock 栏
        if self.page_dot_widths.len() != slots.len() {
            self.page_dot_widths = (0..slots.len())
                .map(|i| if i == active_idx { 1.0 } else { 0.0 })
                .collect();
        } else {
            let dt = ctx.input(|i| i.predicted_dt).clamp(1.0 / 240.0, 0.05);
            let k = if reduce_motion {
                1.0
            } else {
                1.0 - (-dt * 20.0).exp()
            };
            for (i, w) in self.page_dot_widths.iter_mut().enumerate() {
                let goal = if i == active_idx { 1.0 } else { 0.0 };
                let next = *w + (goal - *w) * k;
                if (goal - next).abs() > 0.01 {
                    *w = next;
                    out.animating = true;
                } else {
                    *w = goal;
                }
            }
        }

        let dock_cy = panel_rect.bottom() - 13.5 * d_s;
        let side_clearance = (42.0 * d_s).max(42.0);
        let avail_w = (panel_rect.width() - side_clearance * 2.0).max(60.0 * d_s);
        let count = slots.len().max(1) as f32;
        let slot_gap = if count > 15.0 { 1.2 * d_s } else { 1.5 * d_s };
        let min_cell_w = if count > 15.0 { 13.5 * d_s } else { 15.0 * d_s };
        let max_cell_w =
            ((avail_w - slot_gap * (count - 1.0)) / count).clamp(min_cell_w, 25.0 * d_s);
        let cell_h = 19.0 * d_s;
        let total_dock_w = max_cell_w * count + slot_gap * (count - 1.0);

        // 透明 Dock 条包围盒（供无头测试与底部抓取避让定位，零描边零底色）
        let strip_w = (total_dock_w + 8.0 * d_s).max(44.0 * d_s);
        let strip_h = (21.5 * d_s).min(21.9);
        let strip_rect = Rect::from_center_size(
            Pos2::new(panel_rect.center().x, dock_cy),
            Vec2::new(strip_w, strip_h),
        );
        ui.painter().add(egui::Shape::rect_filled(
            strip_rect,
            7.0 * d_s,
            Color32::TRANSPARENT,
        ));

        let idle_ink = dock_idle_icon_ink(&skin);
        let (dock_active_bg, dock_active_border, active_ink) = dock_active_pill_style(&skin);
        let hover_ink = ensure_contrast_over(skin.text_primary, skin.hover_fill, 4.5);
        let pill_rad = if skin.is_liquid_glass { cell_h * 0.5 } else { 6.5 * d_s };
        let dock_left_x = panel_rect.center().x - total_dock_w * 0.5;

        // iOS 26 液态玻璃浮动底部 Dock 槽 + 速度驱动弹性拉伸滑动水晶透镜
        if skin.is_liquid_glass {
            let track_rect = Rect::from_center_size(
                Pos2::new(panel_rect.center().x, dock_cy),
                Vec2::new(total_dock_w + 6.0 * d_s, cell_h + 2.5 * d_s),
            );
            let track_rad = track_rect.height() * 0.5;
            ui.painter().rect_filled(
                track_rect,
                track_rad,
                Color32::from_rgba_unmultiplied(245, 249, 255, 86),
            );
            if let Some(track_rim) = crate::ui::theme::build_ios26_fresnel_rim_mesh(
                track_rect,
                track_rad,
                (1.1 * d_s).clamp(0.9, 1.7),
                0.68,
                d_s,
                crate::ui::theme::LiquidGlassLightState::default(),
                true,
            ) {
                ui.painter().add(track_rim);
            }

            let target_lens_x = dock_left_x + (active_idx as f32) * (max_cell_w + slot_gap) + max_cell_w * 0.5;
            let lens_id = Id::new("peeko_ios26_dock_lens_spring");
            let dt = ctx.input(|i| i.predicted_dt).clamp(1.0 / 240.0, 0.05);
            let (mut lens_x, mut lens_vx, mut prev_count) = ctx
                .data(|d| d.get_temp::<(f32, f32, usize)>(lens_id))
                .unwrap_or((target_lens_x, 0.0, slots.len()));
            if prev_count != slots.len()
                || (lens_x - target_lens_x).abs() > total_dock_w.max(80.0)
            {
                lens_x = target_lens_x;
                lens_vx = 0.0;
                prev_count = slots.len();
            } else {
                let lens_moving = crate::ui::motion::step_spring_1d(
                    &mut lens_x,
                    &mut lens_vx,
                    target_lens_x,
                    dt,
                    crate::ui::motion::SpringPreset::LIQUID_LENS,
                    0.08,
                    reduce_motion,
                );
                if lens_moving {
                    out.animating = true;
                }
            }
            ctx.data_mut(|d| d.insert_temp(lens_id, (lens_x, lens_vx, prev_count)));

            let speed_norm = if reduce_motion {
                0.0
            } else {
                (lens_vx.abs() / 420.0).clamp(0.0, 1.0)
            };
            let lens_w = max_cell_w * (1.0 + 0.34 * speed_norm);
            let lens_h = cell_h * (1.0 - 0.09 * speed_norm);
            let lens_rect = Rect::from_center_size(
                Pos2::new(lens_x, dock_cy),
                Vec2::new(lens_w, lens_h),
            );
            crate::ui::theme::paint_ios26_glass_droplet(
                ui.painter(),
                lens_rect,
                lens_h * 0.5,
                speed_norm * 0.65,
                0.0,
                true,
                1.0,
                d_s,
            );
        }

        let mut hovered_tip: Option<(Rect, String)> = None;
        let mut cur_x = dock_left_x;
        for (i, slot) in slots.iter().enumerate() {
            let cell_rect = Rect::from_min_size(
                Pos2::new(cur_x, dock_cy - cell_h * 0.5),
                Vec2::new(max_cell_w, cell_h),
            );
            let resp = ui
                .interact(cell_rect, ui.id().with(("peeko_pager_dot", i)), sense)
                .on_hover_cursor(CursorIcon::PointingHand);
            let is_active = i == active_idx;
            let is_hovered = resp.hovered() && panel_interactive;
            resp.widget_info(|| {
                egui::WidgetInfo::selected(
                    egui::WidgetType::SelectableLabel,
                    panel_interactive,
                    is_active,
                    slot.label(),
                )
            });

            let active_t = self.page_dot_widths.get(i).copied().unwrap_or(if is_active { 1.0 } else { 0.0 });
            let (icon_center, icon_sz, icon_col) = if is_active {
                if !skin.is_liquid_glass {
                    ui.painter().rect_filled(cell_rect, pill_rad, dock_active_bg);
                    ui.painter().rect_stroke(
                        cell_rect,
                        pill_rad,
                        Stroke::new((1.0 * d_s).max(1.0), dock_active_border),
                        StrokeKind::Inside,
                    );
                }
                (
                    cell_rect.center(),
                    (14.8 * d_s).min(max_cell_w * 0.72),
                    mix_rgb(idle_ink, active_ink, active_t.clamp(0.55, 1.0)),
                )
            } else if is_hovered {
                if skin.is_liquid_glass {
                    crate::ui::theme::paint_ios26_glass_droplet(
                        ui.painter(),
                        cell_rect.shrink(0.5 * d_s),
                        (cell_h - d_s) * 0.5,
                        0.65,
                        if resp.is_pointer_button_down_on() { 1.0 } else { 0.0 },
                        false,
                        0.72,
                        d_s,
                    );
                } else {
                    ui.painter().rect_filled(cell_rect, pill_rad, skin.hover_fill);
                }
                (
                    cell_rect.center(),
                    (14.4 * d_s).min(max_cell_w * 0.72),
                    hover_ink,
                )
            } else {
                (
                    cell_rect.center(),
                    (14.4 * d_s).min(max_cell_w * 0.72),
                    idle_ink,
                )
            };

            match slot {
                WorkbenchPageSlot::Builtin(PawTab::AiQuota) => {
                    use crate::assist::ai_quota::AiProvider;
                    let mut painted_brand = false;
                    match active_ai_provider {
                        Some(AiProvider::Kiro) => {
                            super::super::icons::paint_kiro_dock_monochrome(
                                ui.painter(),
                                icon_center,
                                icon_sz,
                                icon_col,
                            );
                            painted_brand = true;
                        }
                        Some(provider) if !provider.icon_keeps_brand_palette() => {
                            let logo_sz = (icon_sz * 0.96).clamp(11.0 * d_s, 15.0 * d_s);
                            if super::super::ai_quota_tab::paint_pixel_snapped_logo_tinted(
                                ui.painter(),
                                ui.ctx(),
                                icon_center,
                                logo_sz,
                                provider,
                                icon_col,
                                1.0,
                            ) {
                                painted_brand = true;
                            }
                        }
                        _ => {}
                    }
                    if !painted_brand {
                        super::super::icons::paint_tab_vector_icon(
                            ui.painter(),
                            PawTab::AiQuota,
                            icon_center,
                            icon_sz,
                            icon_col,
                        );
                    }
                }
                WorkbenchPageSlot::Builtin(tab) => {
                    super::super::icons::paint_tab_vector_icon(
                        ui.painter(),
                        *tab,
                        icon_center,
                        icon_sz,
                        icon_col,
                    );
                }
                WorkbenchPageSlot::Plugin { .. } => {
                    super::super::tab_helpers::paint_sparkle_4pt(
                        ui.painter(),
                        icon_center,
                        icon_sz * 0.44,
                        icon_col,
                    );
                }
            }

            if is_hovered {
                hovered_tip = Some((cell_rect, slot.label().to_owned()));
            }
            if panel_interactive && resp.clicked() && !is_active {
                target_slot = Some(slot.clone());
            }
            cur_x += max_cell_w + slot_gap;
        }

        if let Some((cell_rect, label)) = hovered_tip {
            let tip_painter = ctx.layer_painter(egui::LayerId::new(
                Order::Tooltip,
                Id::new("peeko_pager_dock_tooltip"),
            ));
            let tip_bg = skin.surface_elevated;
            let tip_fg = ensure_contrast_over(skin.text_primary, tip_bg, 4.6);
            let galley = tip_painter.layout_no_wrap(
                label,
                tfont(Surface::Panel, TypeRole::Caption, d_s),
                tip_fg,
            );
            let tip_w = galley.size().x + 11.0 * d_s;
            let tip_h = (galley.size().y + 5.0 * d_s).max(17.0 * d_s);
            let min_cx = panel_rect.left() + 6.0 * d_s + tip_w * 0.5;
            let max_cx = (panel_rect.right() - 6.0 * d_s - tip_w * 0.5).max(min_cx);
            let tip_cx = cell_rect.center().x.clamp(min_cx, max_cx);
            let tip_rect = Rect::from_center_size(
                Pos2::new(tip_cx, cell_rect.top() - 4.0 * d_s - tip_h * 0.5),
                Vec2::new(tip_w, tip_h),
            );
            let tip_rad = tip_h * 0.5;
            if skin.is_liquid_glass {
                crate::ui::theme::paint_ios26_glass_droplet(
                    &tip_painter,
                    tip_rect,
                    tip_rad,
                    0.55,
                    0.0,
                    true,
                    0.96,
                    d_s,
                );
            } else {
                soft_card_shadow(&tip_painter, tip_rect, tip_rad);
                tip_painter.rect_filled(tip_rect, tip_rad, tip_bg);
                tip_painter.rect_stroke(
                    tip_rect,
                    tip_rad,
                    Stroke::new(
                        (1.0_f32 * d_s).max(1.0_f32),
                        mix_rgb(tip_bg, skin.text_primary, 0.18),
                    ),
                    StrokeKind::Inside,
                );
            }
            paint_crisp_galley(
                &tip_painter,
                tip_rect.center() - galley.mesh_bounds.center().to_vec2(),
                galley,
                tip_fg,
            );
        }

        // 3. 指针位于面板内且未被当前页滚动列表/控件接管时，滚轮顺滑切页
        if target_slot.is_none() && panel_interactive && !out.editing_text {
            let top_hdr_zone = Rect::from_min_max(
                panel_rect.min,
                Pos2::new(panel_rect.max.x, top_hdr_bottom_y.max(panel_rect.min.y + 26.0 * d_s)),
            );
            let bot_dots_zone = Rect::from_min_max(
                Pos2::new(panel_rect.min.x, panel_rect.bottom() - 25.0 * d_s),
                panel_rect.max,
            );
            let ptr_in_wheel_zone = ctx
                .input(|i| i.pointer.hover_pos().or_else(|| i.pointer.interact_pos()))
                .is_some_and(|p| {
                    if !panel_rect.contains(p) {
                        return false;
                    }
                    let in_top_hdr = top_hdr_zone.contains(p);
                    let in_bot_dots = bot_dots_zone.contains(p);
                    in_top_hdr || in_bot_dots || !super::super::is_panel_wheel_owned(ui.ctx())
                });
            if ptr_in_wheel_zone {
                let pass_nr = ctx.cumulative_pass_nr();
                let (scroll, now_t) =
                    ctx.input(|i| (i.raw_scroll_delta.y + i.raw_scroll_delta.x, i.time));
                if scroll.abs() > 0.1 {
                    let wheel_id = Id::new("peeko_pager_wheel_accum");
                    let (mut accum, mut last_at, mut last_step_at, mut last_step_pass) = ctx
                        .data(|d| d.get_temp::<(f32, f64, f64, u64)>(wheel_id))
                        .unwrap_or((0.0, 0.0, -1.0, u64::MAX));
                    if (now_t > 0.0 && (now_t - last_at).abs() > 0.20) || accum * scroll < 0.0 {
                        accum = 0.0;
                    }
                    last_at = now_t;
                    accum += scroll;
                    let step_ready = pass_nr != last_step_pass
                        && (now_t <= 0.0
                            || last_step_at < 0.0
                            || (now_t - last_step_at).abs() >= 0.08);
                    if accum.abs() >= 8.0 && step_ready {
                        let forward = accum < 0.0;
                        accum = 0.0;
                        last_step_at = now_t;
                        last_step_pass = pass_nr;
                        let next = if forward {
                            (active_idx + 1) % slots.len()
                        } else {
                            (active_idx + slots.len() - 1) % slots.len()
                        };
                        target_slot = slots.get(next).cloned();
                        ctx.input_mut(|i| {
                            i.raw_scroll_delta = Vec2::ZERO;
                            i.smooth_scroll_delta = Vec2::ZERO;
                        });
                    }
                    ctx.data_mut(|d| {
                        d.insert_temp(wheel_id, (accum, last_at, last_step_at, last_step_pass))
                    });
                }
            }
        }

        if let Some(target) = target_slot {
            self.select_workbench_slot(target, out);
        }

        (side_chevron_rects, Some(strip_rect))
    }
}

pub(in crate::ui::paw_panel) fn workbench_text(
    ui: &mut egui::Ui,
    value: impl Into<String>,
    size: f32,
    weight: Weight,
    color: Color32,
) -> egui::Response {
    let s = active_drawer_scale(ui.ctx());
    let role = if size >= 14.5 {
        TypeRole::Title2
    } else if size >= 12.6 {
        TypeRole::Headline
    } else if size >= 12.0 {
        TypeRole::Body
    } else if size >= 11.2 {
        TypeRole::Callout
    } else if size >= 10.6 {
        TypeRole::Footnote
    } else {
        TypeRole::Caption
    };
    let text = egui::RichText::new(value)
        .font(tfont_w(Surface::Panel, role, weight, s))
        .color(color);
    ui.add(egui::Label::new(text).truncate())
}

#[allow(dead_code)]
pub(in crate::ui::paw_panel) fn workbench_number(
    ui: &mut egui::Ui,
    number: impl Into<String>,
    unit: &str,
    color: Color32,
) {
    let s = active_drawer_scale(ui.ctx());
    let skin = active_desktop_skin(ui.ctx());
    let number = ui
        .painter()
        .layout_no_wrap(number.into(), tfont(Surface::Panel, TypeRole::Display, s), color);
    let unit = (!unit.is_empty()).then(|| {
        ui.painter().layout_no_wrap(
            unit.to_owned(),
            crate::ui::theme::display_unit_font(Surface::Panel, s),
            skin.text_secondary,
        )
    });
    let bounds = number.mesh_bounds;
    let unit_width = unit.as_ref().map_or(0.0, |g| g.size().x + 5.5 * s);
    let (row, _) = ui.allocate_exact_size(
        Vec2::new(bounds.width() + unit_width, bounds.height().max(30.0 * s)),
        Sense::hover(),
    );
    let baseline = row.center().y + bounds.height() * 0.5;
    paint_crisp_galley(
        ui.painter(),
        Pos2::new(row.left() - bounds.min.x, baseline - bounds.max.y),
        number,
        color,
    );
    if let Some(unit) = unit {
        let ink = unit.mesh_bounds;
        let x = row.left() + bounds.width() + 5.5 * s;
        paint_crisp_galley(
            ui.painter(),
            Pos2::new(x - ink.min.x, baseline - ink.max.y - s),
            unit,
            skin.text_secondary,
        );
    }
}

/// 计算底部 Dock 当前选中项的雾蓝高亮框底色、不透明内描边与高对比度图标前景色。
/// 底色与描边均经 `mix_rgb` 预混合保持 100% 不透明，杜绝深色/磨砂主题过曝发白与圆角白点伪影。
pub(crate) fn dock_active_pill_style(
    skin: &crate::ui::theme::DesktopSkinPalette,
) -> (Color32, Color32, Color32) {
    if skin.is_liquid_glass {
        let ink = ensure_contrast_over(Color32::from_rgb(38, 86, 128), Color32::WHITE, 4.6);
        (Color32::TRANSPARENT, Color32::TRANSPARENT, ink)
    } else if skin.is_dark {
        let bg = mix_rgb(skin.surface, Color32::from_rgb(82, 138, 184), 0.28);
        let border = mix_rgb(bg, Color32::from_rgb(138, 190, 236), 0.42);
        let ink = ensure_contrast_over(Color32::from_rgb(176, 218, 252), bg, 4.6);
        (bg, border, ink)
    } else {
        let bg = Color32::from_rgb(228, 240, 250);
        let border = mix_rgb(bg, Color32::from_rgb(150, 190, 224), 145.0 / 255.0);
        let ink = ensure_contrast_over(Color32::from_rgb(38, 86, 128), bg, 4.6);
        (bg, border, ink)
    }
}

/// 计算底部 Dock 未选中图标前景色：
/// - 杜绝将 `text_muted` 向 `surface` 压暗/冲淡导致磨砂透底在纯白或纯黑壁纸下对比度坍塌；
/// - 深色实时毛玻璃主题（流光幻彩 / 深空磨砂等）按叠在纯白窗口上的最差合成底色做对比度保底；
/// - 浅色实时毛玻璃主题（液态玻璃 / 晴雪磨砂等）按叠在纯黑壁纸上的最差合成底色做对比度保底。
pub(crate) fn dock_idle_icon_ink(skin: &crate::ui::theme::DesktopSkinPalette) -> Color32 {
    let translucent = skin.uses_backdrop_blur || skin.surface_glass.a() < 245;
    if skin.is_dark {
        if translucent {
            let alpha = (f32::from(skin.surface_glass.a()) / 255.0).clamp(0.68, 0.90);
            let worst_bright_backdrop =
                mix_rgb(Color32::WHITE, skin.surface, (alpha * 0.90).clamp(0.66, 0.76));
            let lifted = mix_rgb(skin.text_secondary, skin.text_primary, 0.52);
            ensure_contrast_over(lifted, worst_bright_backdrop, 3.8)
        } else {
            ensure_contrast_over(skin.text_secondary, skin.surface, 5.5)
        }
    } else if translucent {
        let alpha = (f32::from(skin.surface_glass.a()) / 255.0).clamp(0.62, 0.92);
        let worst_dark_backdrop = mix_rgb(Color32::BLACK, skin.surface, alpha);
        ensure_contrast_over(skin.text_secondary, worst_dark_backdrop, 4.5)
    } else {
        ensure_contrast_over(
            mix_rgb(skin.text_muted, skin.text_secondary, 0.55),
            skin.surface,
            4.8,
        )
    }
}
