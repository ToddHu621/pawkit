//! 养宠日常照顾分页（猫粮余量与定期护理任务）。

use super::super::*;
use super::{
    fit_single_line, paint_auto_capsule_btn, paint_capsule_label_btn, paint_thin_bar,
};
use crate::ui::island_paint::page_domain_colors;
use crate::ui::theme::{display_unit_font, tfont, tfont_w, Surface, TypeRole};

impl PawPanelState {
    pub(in crate::ui::paw_panel) fn render_tab_care(
        &mut self,
        ui: &mut egui::Ui,
        body: &PawPanelBodyData<'_>,
        out: &mut PawFrameOutput,
    ) {
        let s = active_drawer_scale(ui.ctx());
        let skin = active_desktop_skin(ui.ctx());
        let dom = page_domain_colors(PawTab::Care, &skin);
        let today = body.now.date_naive();
        let food = &body.settings.food;
        let (remaining_g, remaining_days) = food.remaining_grams_and_days(today);
        let low_food = remaining_g == 0 || remaining_days <= food.warn_days_left;
        let num_col = if low_food {
            dom.warn_accent
        } else {
            skin.text_primary
        };
        let meter_col = if low_food {
            dom.warn_accent
        } else {
            dom.accent
        };

        let mut tasks: Vec<_> = body
            .settings
            .care_tasks
            .iter()
            .filter(|task| task.enabled)
            .collect();
        tasks.sort_by_key(|task| task.days_remaining(today));

        let total_w = ui.available_width();
        let gap = 8.0 * s;
        let left_w = (132.0 * s).min((total_w * 0.40).max(110.0 * s));
        let right_w = (total_w - left_w - gap).max(120.0 * s);
        let ideal_h = if tasks.len() <= 3 {
            96.0 * s
        } else {
            104.0 * s
        };
        let avail_h = ui.available_height();
        let col_h = if avail_h.is_finite() && avail_h > 64.0 * s {
            ideal_h.min(avail_h)
        } else {
            ideal_h
        };

        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = gap;

            // 左栏：口粮天数大字 + 状态胶囊（0g 强制「已吃完」）+ 细进度条 + 品牌克数 + [拆新粮][去设置]
            ui.allocate_ui_with_layout(
                Vec2::new(left_w, col_h),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.set_width(left_w);
                    ui.spacing_mut().item_spacing.y = 3.2 * s;

                    let (tag, tag_fg, tag_bg) = if remaining_g == 0 {
                        (
                            "已吃完",
                            ensure_contrast_over(dom.warn_accent, dom.chip_bg, 4.5),
                            dom.chip_bg,
                        )
                    } else if remaining_days <= food.warn_days_left {
                        (
                            "建议补粮",
                            ensure_contrast_over(dom.warn_accent, dom.chip_bg, 4.5),
                            dom.chip_bg,
                        )
                    } else if !food.enabled {
                        ("免提醒", skin.text_secondary, dom.chip_bg)
                    } else {
                        ("余粮充足", dom.accent_pill_fg, dom.accent_pill_bg)
                    };

                    split_row(
                        ui,
                        30.0 * s,
                        |ui| {
                            let g_num = ui.painter().layout_no_wrap(
                                remaining_days.to_string(),
                                tfont(Surface::Panel, TypeRole::Display, s),
                                num_col,
                            );
                            let g_unit = ui.painter().layout_no_wrap(
                                "天口粮".to_owned(),
                                display_unit_font(Surface::Panel, s),
                                skin.text_secondary,
                            );
                            let avail = ui.available_width().max(24.0 * s);
                            let (r, _) =
                                ui.allocate_exact_size(Vec2::new(avail, 30.0 * s), Sense::hover());
                            let ny = r.center().y - g_num.mesh_bounds.center().y;
                            let baseline_y = ny + g_num.mesh_bounds.max.y;
                            let uy = (baseline_y - g_unit.mesh_bounds.max.y).max(r.top());
                            let ux = r.left() + g_num.size().x + 2.0 * s;
                            paint_crisp_galley(
                                &ui.painter().with_clip_rect(r),
                                Pos2::new(r.left(), ny),
                                g_num,
                                num_col,
                            );
                            if ux < r.right() - 4.0 * s {
                                paint_crisp_galley(
                                    &ui.painter().with_clip_rect(r),
                                    Pos2::new(ux, uy),
                                    g_unit,
                                    skin.text_secondary,
                                );
                            }
                        },
                        |ui| {
                            let tg = ui.painter().layout_no_wrap(
                                tag.to_owned(),
                                tfont(Surface::Panel, TypeRole::Caption, s),
                                tag_fg,
                            );
                            let th = 18.0 * s;
                            let tw = tg.size().x + 9.0 * s;
                            let (tr, _) =
                                ui.allocate_exact_size(Vec2::new(tw, th), Sense::hover());
                            ui.painter().rect_filled(tr, th * 0.5, tag_bg);
                            paint_crisp_galley(
                                &ui.painter().with_clip_rect(tr),
                                tr.center() - tg.size() * 0.5,
                                tg,
                                tag_fg,
                            );
                        },
                    );

                    let food_ratio = remaining_g as f32 / food.bag_grams.max(1) as f32;
                    let (bar_r, _) =
                        ui.allocate_exact_size(Vec2::new(left_w, 5.5 * s), Sense::hover());
                    paint_thin_bar(ui.painter(), bar_r, food_ratio, dom.ring_track, meter_col, s);

                    let brand = if food.brand_note.trim().is_empty() {
                        "进宝口粮"
                    } else {
                        food.brand_note.trim()
                    };
                    let note_g = fit_single_line(
                        ui,
                        &format!("{brand} · 剩 {remaining_g}g"),
                        tfont(Surface::Panel, TypeRole::Footnote, s),
                        skin.text_muted,
                        left_w,
                    );
                    let (nr, _) =
                        ui.allocate_exact_size(Vec2::new(left_w, 14.5 * s), Sense::hover());
                    paint_crisp_galley(
                        &ui.painter().with_clip_rect(nr),
                        Pos2::new(nr.left(), nr.center().y - note_g.size().y * 0.5),
                        note_g,
                        skin.text_muted,
                    );

                    let btn_h = 24.0 * s;
                    let used = 30.0 * s + 5.5 * s + 14.5 * s + 3.2 * s * 3.0;
                    ui.add_space((col_h - used - btn_h - 1.5 * s).max(1.5 * s));

                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.5 * s;
                        let half_w = ((left_w - 4.5 * s) * 0.5).max(46.0 * s);
                        if paint_capsule_label_btn(
                            ui,
                            "拆新粮",
                            Vec2::new(half_w, btn_h),
                            dom.chip_bg,
                            dom.chip_hover,
                            skin.text_primary,
                            TypeRole::Callout,
                            Weight::Medium,
                            s,
                        )
                        .clicked()
                        {
                            out.commands.push(StageCommand::ResetFoodBag);
                        }
                        if paint_capsule_label_btn(
                            ui,
                            "去设置",
                            Vec2::new(half_w, btn_h),
                            dom.chip_bg,
                            dom.chip_hover,
                            skin.text_primary,
                            TypeRole::Callout,
                            Weight::Regular,
                            s,
                        )
                        .clicked()
                        {
                            out.commands.push(StageCommand::OpenSettingsSection(crate::ui::settings_view::SettingsSection::PetCare));
                        }
                    });
                },
            );

            // 右栏：#161618 圆角内卡 + 可滚动护理列表
            let (right_rect, _) =
                ui.allocate_exact_size(Vec2::new(right_w, col_h), Sense::hover());
            ui.painter().rect_filled(right_rect, 11.0 * s, dom.card_bg);

            if tasks.is_empty() {
                paint_paw_icon(
                    ui.painter(),
                    Pos2::new(right_rect.center().x, right_rect.center().y - 10.0 * s),
                    22.0 * s,
                    dom.accent,
                );
                let eg = fit_single_line(
                    ui,
                    "护理日程一切妥当",
                    tfont(Surface::Panel, TypeRole::Callout, s),
                    skin.text_muted,
                    right_rect.width() - 12.0 * s,
                );
                paint_crisp_galley(
                    &ui.painter().with_clip_rect(right_rect),
                    Pos2::new(
                        right_rect.center().x - eg.size().x * 0.5,
                        right_rect.center().y + 7.5 * s,
                    ),
                    eg,
                    skin.text_muted,
                );
            } else {
                let inner_rect = right_rect.shrink2(Vec2::new(6.5 * s, 5.0 * s));
                let mut card_ui = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(inner_rect)
                        .layout(egui::Layout::top_down(egui::Align::Min)),
                );
                let inner_clip = inner_rect.intersect(ui.clip_rect());
                card_ui.set_clip_rect(inner_clip);
                card_ui.spacing_mut().scroll.bar_width = 2.6 * s;

                let scroll_out = egui::ScrollArea::vertical()
                    .id_salt("peeko_care_right_list")
                    .max_height(inner_rect.height())
                    .min_scrolled_height(0.0)
                    .auto_shrink([false, true])
                    .show(&mut card_ui, |ui| {
                        ui.set_width(inner_rect.width());
                        ui.spacing_mut().item_spacing.y = 2.0 * s;

                        for task in tasks {
                            let remaining = task.days_remaining(today);
                            let (status, status_col) = if remaining <= 0 {
                                ("到期".to_owned(), dom.warn_accent)
                            } else {
                                (format!("{remaining}天后"), skin.text_muted)
                            };
                            ui.push_id(&task.id, |ui| {
                                split_row(
                                    ui,
                                    22.0 * s,
                                    |ui| {
                                        let avail = ui.available_width().max(24.0 * s);
                                        let tg = fit_single_line(
                                            ui,
                                            &task.title,
                                            tfont_w(Surface::Panel, TypeRole::Body, Weight::Bold, s),
                                            skin.text_primary,
                                            avail,
                                        );
                                        let (tr, _) = ui.allocate_exact_size(
                                            Vec2::new(avail, 22.0 * s),
                                            Sense::hover(),
                                        );
                                        if ui.is_rect_visible(tr) {
                                            paint_crisp_galley(
                                                &ui.painter().with_clip_rect(tr),
                                                Pos2::new(
                                                    tr.left(),
                                                    tr.center().y - tg.size().y * 0.5,
                                                ),
                                                tg,
                                                skin.text_primary,
                                            );
                                        }
                                    },
                                    |ui| {
                                        ui.spacing_mut().item_spacing.x = 4.5 * s;
                                        if paint_auto_capsule_btn(
                                            ui,
                                            "已做",
                                            18.5 * s,
                                            6.8 * s,
                                            dom.chip_bg,
                                            dom.chip_hover,
                                            skin.text_primary,
                                            TypeRole::Caption,
                                            Weight::Medium,
                                            s,
                                        )
                                        .clicked()
                                        {
                                            out.commands
                                                .push(StageCommand::MarkCareDone(task.id.clone()));
                                        }
                                        let sg = ui.painter().layout_no_wrap(
                                            status,
                                            tfont(Surface::Panel, TypeRole::Caption, s),
                                            status_col,
                                        );
                                        let (sr, _) = ui.allocate_exact_size(
                                            Vec2::new(sg.size().x + 2.0 * s, 18.5 * s),
                                            Sense::hover(),
                                        );
                                        if ui.is_rect_visible(sr) {
                                            paint_crisp_galley(
                                                &ui.painter().with_clip_rect(sr),
                                                Pos2::new(
                                                    sr.right() - sg.size().x,
                                                    sr.center().y - sg.size().y * 0.5,
                                                ),
                                                sg,
                                                status_col,
                                            );
                                        }
                                    },
                                );
                            });
                        }
                    });
                if scroll_out.content_size.y > scroll_out.inner_rect.height() + 1.0
                    && ui.rect_contains_pointer(scroll_out.inner_rect)
                {
                    super::super::mark_panel_wheel_owned(ui.ctx());
                }
            }
        });
    }
}
