//! AI 额度顶部 20pt 账号条：账号页签注水分配、滚轮切号与状态刷新按钮。

use super::super::*;
use super::fit_label_to_px;
use super::model::format_strip_status_text;
use super::rings::{quota_refresh_icon_btn, quota_strip_nav_btn};
use crate::assist::ai_quota::{AiAccount, AiAccountStatus};
use crate::ui::theme::{tfont, tfont_w, Surface, TypeRole};
use std::f32::consts::TAU;

impl PawPanelState {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_ai_account_strip(
        &mut self,
        ui: &mut egui::Ui,
        skin: &DesktopSkinPalette,
        s: f32,
        accounts: &[&AiAccount],
        selected_idx: usize,
        status: Option<&AiAccountStatus>,
        refreshing: bool,
        recent_hint: bool,
        reduce_motion: bool,
        out: &mut PawFrameOutput,
    ) {
        let total = accounts.len();
        let mut select_id: Option<String> = None;
        let mut do_refresh = false;

        let (status_txt, is_stale) = format_strip_status_text(status, refreshing, recent_hint);
        let spinning = (refreshing || recent_hint) && !reduce_motion;
        let spin_rad = if spinning {
            out.animating = true;
            ((ui.ctx().input(|i| i.time) as f32) * 5.2).rem_euclid(TAU)
        } else {
            0.0
        };

        let strip_scope = ui.scope(|ui| {
            split_row(
                ui,
                20.0 * s,
                |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0 * s;
                    let avail = ui.available_width();
                    if total == 1 {
                        let acc = accounts[0];
                        let eff_rgb = acc.effective_rgb();
                        let brand_col = ensure_contrast_over(
                            Color32::from_rgb(eff_rgb[0], eff_rgb[1], eff_rgb[2]),
                            skin.surface,
                            3.2,
                        );
                        let (dot_r, _) =
                            ui.allocate_exact_size(Vec2::new(8.0 * s, 20.0 * s), Sense::hover());
                        ui.painter()
                            .circle_filled(dot_r.center(), 3.0 * s, brand_col);
                        let g = fit_label_to_px(
                            ui,
                            acc.display_name(),
                            tfont_w(Surface::Panel, TypeRole::Body, Weight::Bold, s),
                            (avail - 14.0 * s).max(24.0 * s),
                            skin.text_primary,
                        );
                        let (tr, _) = ui.allocate_exact_size(
                            Vec2::new(g.size().x, 20.0 * s),
                            Sense::hover(),
                        );
                        paint_crisp_galley(
                            ui.painter(),
                            Pos2::new(tr.left(), tr.center().y - g.mesh_bounds.center().y),
                            g,
                            skin.text_primary,
                        );
                        return;
                    }

                    let per_page = if total > 4 {
                        if avail < 220.0 * s { 3 } else { 4 }
                    } else if total > 3 && avail < 200.0 * s {
                        3
                    } else {
                        4
                    };
                    let page_start = if total <= per_page {
                        0
                    } else {
                        (selected_idx / per_page) * per_page
                    };
                    let shown_end = (page_start + per_page).min(total);
                    let visible = &accounts[page_start..shown_end];
                    let shown_cnt = visible.len().max(1) as f32;
                    let show_nav = total > per_page;
                    let nav_arrows_w = if show_nav { 48.0 * s } else { 0.0 };
                    let gaps_w = (shown_cnt - 1.0).max(0.0) * 6.0 * s;
                    let min_tab_w = 36.0 * s;
                    let tab_budget = (avail - nav_arrows_w - gaps_w - 2.0 * s).max(min_tab_w * shown_cnt);
                    let natural_widths: Vec<f32> = visible
                        .iter()
                        .map(|acc| {
                            let is_sel = acc.id == accounts[selected_idx].id;
                            let weight = if is_sel { Weight::Bold } else { Weight::Regular };
                            let font = tfont_w(Surface::Panel, TypeRole::Body, weight, s);
                            let text_w = ui
                                .painter()
                                .layout_no_wrap(
                                    acc.display_name().to_string(),
                                    font,
                                    skin.text_primary,
                                )
                                .size()
                                .x;
                            // 额外保留 0.5pt 余量，避免浮点舍入误触发省略号截断
                            (text_w + 10.0 * s + 0.5).max(28.0 * s)
                        })
                        .collect();
                    let tab_widths = allocate_tab_widths(&natural_widths, tab_budget, min_tab_w);

                    if show_nav && quota_strip_nav_btn(ui, "‹", skin, s).clicked() {
                        let prev = (selected_idx + total - 1) % total;
                        select_id = Some(accounts[prev].id.clone());
                    }
                    for (acc, &tab_max_w) in visible.iter().zip(tab_widths.iter()) {
                        let is_sel = acc.id == accounts[selected_idx].id;
                        let eff_rgb = acc.effective_rgb();
                        if account_tab_btn(
                            ui,
                            acc.display_name(),
                            tab_max_w,
                            eff_rgb,
                            is_sel,
                            skin,
                            s,
                        )
                        .clicked()
                            && !is_sel
                        {
                            select_id = Some(acc.id.clone());
                        }
                    }
                    if show_nav && quota_strip_nav_btn(ui, "›", skin, s).clicked() {
                        let next = (selected_idx + 1) % total;
                        select_id = Some(accounts[next].id.clone());
                    }
                },
                |ui| {
                    // split_row 右侧为 right_to_left：先放最右侧的刷新图标，再放紧邻其左的时间戳
                    ui.spacing_mut().item_spacing.x = 4.0 * s;
                    if quota_refresh_icon_btn(ui, skin, s, spin_rad, refreshing || recent_hint)
                        .clicked()
                        && !refreshing
                    {
                        do_refresh = true;
                    }
                    let ts_col = if is_stale {
                        ensure_contrast_over(
                            Color32::from_rgb(0xF5, 0x9E, 0x0B),
                            skin.surface,
                            3.5,
                        )
                    } else {
                        skin.text_muted
                    };
                    paint_crisp_tag_text(ui, &status_txt, TypeRole::Footnote, s, ts_col);
                },
            );
        });

        if total > 1 && ui.rect_contains_pointer(strip_scope.response.rect) {
            super::super::mark_panel_wheel_owned(ui.ctx());
            if select_id.is_none() {
                let wheel = ui.input(|i| i.raw_scroll_delta.y + i.raw_scroll_delta.x);
                if wheel.abs() >= 12.0 {
                    let next = if wheel < 0.0 {
                        (selected_idx + 1) % total
                    } else {
                        (selected_idx + total - 1) % total
                    };
                    select_id = Some(accounts[next].id.clone());
                    ui.ctx().input_mut(|i| {
                        i.raw_scroll_delta = Vec2::ZERO;
                        i.smooth_scroll_delta = Vec2::ZERO;
                    });
                }
            }
        }
        if let Some(id) = select_id {
            self.measured_tab_panel_h = None;
            out.commands.push(StageCommand::SelectAiQuotaAccount(id));
        }
        if do_refresh {
            self.ai_refresh_feedback_until = Some(Instant::now() + Duration::from_millis(1200));
            out.commands.push(StageCommand::RefreshAiQuota);
        }
    }
}

/// 按注水法（water-filling）为账号页签分配最大宽度：
/// - 若所有页签自然宽度之和不超过 `budget`，每个页签保留 100% 完整自然宽度（零截断）；
/// - 若超出 `budget`，短页签先按自然宽度保留，剩余全部空间公平分给长页签，避免短页签白白浪费配额导致长页签误截断。
pub(super) fn allocate_tab_widths(natural: &[f32], budget: f32, min_tab_w: f32) -> Vec<f32> {
    let n = natural.len();
    if n == 0 {
        return Vec::new();
    }
    let total_natural: f32 = natural.iter().sum();
    if total_natural <= budget {
        return natural.to_vec();
    }
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|&a, &b| natural[a].total_cmp(&natural[b]));
    let mut out = vec![min_tab_w; n];
    let mut rem_budget = budget.max(min_tab_w * n as f32);
    let mut rem_cnt = n;
    for (pos, &idx) in order.iter().enumerate() {
        let fair = (rem_budget / rem_cnt as f32).max(min_tab_w);
        if natural[idx] <= fair {
            out[idx] = natural[idx];
            rem_budget = (rem_budget - natural[idx]).max(0.0);
            rem_cnt -= 1;
        } else {
            for &rest_idx in &order[pos..] {
                out[rest_idx] = fair;
            }
            break;
        }
    }
    out
}

fn paint_crisp_tag_text(ui: &mut egui::Ui, val: &str, role: TypeRole, s: f32, color: Color32) {
    let g = ui
        .painter()
        .layout_no_wrap(val.to_string(), tfont(Surface::Panel, role, s), color);
    let (rect, _) = ui.allocate_exact_size(g.size(), Sense::hover());
    paint_crisp_galley(ui.painter(), rect.min, g, color);
}

/// 顶部 20pt 精简账号页签（对齐剪贴板筛选页签的轻量底线风格，告别厚重气泡撑高顶栏）：
/// - 选中态：清晰 Semibold 主字色 + 底部 2pt 圆角品牌强调短线；
/// - 未选中态：柔和次字色，悬停时浮现极轻柔底并提亮前景字。
fn account_tab_btn(
    ui: &mut egui::Ui,
    label: &str,
    max_tab_w: f32,
    brand_rgb: [u8; 3],
    selected: bool,
    skin: &DesktopSkinPalette,
    s: f32,
) -> egui::Response {
    let brand_col = ensure_contrast_over(
        Color32::from_rgb(brand_rgb[0], brand_rgb[1], brand_rgb[2]),
        skin.surface,
        3.2,
    );
    let weight = if selected {
        Weight::Bold
    } else {
        Weight::Regular
    };
    let font = tfont_w(Surface::Panel, TypeRole::Body, weight, s);
    let pad_x = 5.0 * s;
    let max_text_w = (max_tab_w - pad_x * 2.0).max(16.0 * s);
    let text_col = if selected {
        skin.text_primary
    } else {
        skin.text_secondary
    };
    let g = fit_label_to_px(ui, label, font.clone(), max_text_w, text_col);
    let w = (g.size().x + pad_x * 2.0).clamp(28.0 * s, max_tab_w);
    let h = 20.0 * s;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, h), Sense::click());
    resp.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, selected, label)
    });
    if ui.is_rect_visible(rect) {
        let hovered = resp.hovered() || resp.has_focus();
        if !selected && hovered {
            let hover_rect = rect.shrink2(Vec2::new(0.0, 1.5 * s));
            ui.painter()
                .rect_filled(hover_rect, hover_rect.height() * 0.5, skin.hover_fill);
        }
        let draw_fg = if selected || hovered {
            skin.text_primary
        } else {
            skin.text_secondary
        };
        let draw_g = if draw_fg == text_col {
            g
        } else {
            fit_label_to_px(ui, label, font, max_text_w, draw_fg)
        };
        let text_w = draw_g.size().x;
        let center = rect.center() - Vec2::new(0.0, 1.0 * s);
        paint_crisp_galley(
            ui.painter(),
            center - draw_g.mesh_bounds.center().to_vec2(),
            draw_g,
            draw_fg,
        );
        if selected {
            let line = Rect::from_center_size(
                Pos2::new(rect.center().x, rect.bottom() - 1.2 * s),
                Vec2::new(text_w.min(24.0 * s).max(12.0 * s), 2.0 * s),
            );
            ui.painter().rect_filled(line, s, brand_col);
        }
    }
    resp.on_hover_cursor(CursorIcon::PointingHand)
}
