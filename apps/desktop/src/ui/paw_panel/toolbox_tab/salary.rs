//! 子工具 ⑤：财富翠绿实时每秒收入（主界面 + 胶囊实时收入药丸 + 20fps/1Hz 自适应调度）。

use super::super::assistant_tabs::{fit_single_line_galley, mix_tint};
use super::super::*;
use super::capsule::{CapsuleToolboxPill, CapsuleToolboxTone};
use super::icons::{paint_pencil_glyph, paint_salary_app_icon};
use super::ios_ui::{ios_divider_color, ios_group_fill, ios_well_fill, IOS_BLUE, IOS_EMERALD, IOS_ORANGE};
use super::registry::ToolboxToolModule;
use super::salary_settings::render_toolbox_salary_settings;
use super::{ToolboxSubview, ToolboxUiState};
use crate::assist::toolbox_data::{SalaryDayPhase, ToolboxTool};
use crate::ui::i18n::{active_locale, l_loc, AppLocale};
use crate::ui::theme::{
    build_rounded_vgrad_mesh, linear_scale_alpha, tfont, tfont_w, Surface, TypeRole, Weight,
};
use chrono::{DateTime, Local};
use std::time::Duration;

pub(super) struct SalaryTool;

impl ToolboxToolModule for SalaryTool {
    fn tool(&self) -> ToolboxTool {
        ToolboxTool::Salary
    }

    fn header_title(&self, state: &ToolboxUiState) -> &'static str {
        if state.salary_settings_open {
            "薪资设置"
        } else {
            "每秒收入"
        }
    }

    fn has_active_submode(&self, state: &ToolboxUiState) -> bool {
        state.salary_settings_open
    }

    fn step_back(&self, state: &mut ToolboxUiState) -> bool {
        if state.salary_settings_open {
            state.salary_settings_open = false;
            state.salary_draft = None;
            true
        } else {
            false
        }
    }

    fn on_leave(&self, state: &mut ToolboxUiState) {
        state.salary_settings_open = false;
        state.salary_draft = None;
    }

    fn paint_app_icon(
        &self,
        painter: &egui::Painter,
        rect: Rect,
        skin: &DesktopSkinPalette,
        hovered: bool,
        dimmed: bool,
        s: f32,
    ) {
        paint_salary_app_icon(painter, rect, skin, hovered, dimmed, s);
    }

    fn render_body(
        &self,
        state: &mut ToolboxUiState,
        ui: &mut egui::Ui,
        body: &PawPanelBodyData<'_>,
        accent: Color32,
        skin: &DesktopSkinPalette,
        s: f32,
        _out: &mut PawFrameOutput,
    ) -> bool {
        if state.salary_settings_open {
            render_toolbox_salary_settings(state, ui, accent, skin, s)
        } else {
            state.salary_draft = None;
            render_toolbox_salary(state, ui, body.now, skin, s);
            false
        }
    }

    fn next_repaint_wait(
        &self,
        state: &mut ToolboxUiState,
        body: &PawPanelBodyData<'_>,
    ) -> Option<Duration> {
        if state.subview == ToolboxSubview::Tool(ToolboxTool::Salary) && !state.salary_settings_open
        {
            let snap = state.store.salary.compute_at(body.now);
            let ticking = snap.phase == SalaryDayPhase::Working
                || (snap.phase == SalaryDayPhase::AfterWork && state.store.salary.count_overtime);
            Some(if ticking {
                Duration::from_millis(50)
            } else {
                Duration::from_secs(1)
            })
        } else {
            None
        }
    }

    fn capsule_priority(&self) -> u8 {
        10
    }

    fn capsule_pill(
        &self,
        state: &ToolboxUiState,
        now: DateTime<Local>,
    ) -> Option<CapsuleToolboxPill> {
        if !state.store.salary.show_in_capsule {
            return None;
        }
        let snap = state.store.salary.compute_at(now);
        let earned = snap.earned_today.max(0.0);
        let text = if earned >= 10_000.0 {
            format!("¥{earned:.0}")
        } else {
            format!("¥{earned:.2}")
        };
        let tone = match snap.phase {
            SalaryDayPhase::Working => CapsuleToolboxTone::Emerald,
            SalaryDayPhase::AfterWork if state.store.salary.count_overtime => {
                CapsuleToolboxTone::Amber
            }
            SalaryDayPhase::BeforeWork | SalaryDayPhase::AfterWork => {
                CapsuleToolboxTone::MutedEmerald
            }
        };
        Some(CapsuleToolboxPill {
            tool: ToolboxTool::Salary,
            text,
            tone,
        })
    }

    fn paint_capsule_glyph(
        &self,
        painter: &egui::Painter,
        center: Pos2,
        size: f32,
        color: Color32,
        s: f32,
    ) {
        let r = size * 0.47;
        painter.circle_filled(center, r, linear_scale_alpha(color, 0.16));
        painter.circle_stroke(center, r, Stroke::new((1.05 * s).max(0.95), color));
        let st = Stroke::new((1.05 * s).max(0.95), color);
        let junction = Pos2::new(center.x, center.y - 0.15 * s);
        painter.line_segment(
            [Pos2::new(center.x - 2.0 * s, center.y - 2.35 * s), junction],
            st,
        );
        painter.line_segment(
            [Pos2::new(center.x + 2.0 * s, center.y - 2.35 * s), junction],
            st,
        );
        painter.line_segment([junction, Pos2::new(center.x, center.y + 2.55 * s)], st);
        painter.line_segment(
            [
                Pos2::new(center.x - 1.85 * s, center.y + 0.85 * s),
                Pos2::new(center.x + 1.85 * s, center.y + 0.85 * s),
            ],
            st,
        );
    }

    fn collapsed_capsule_tick_wait(
        &self,
        state: &ToolboxUiState,
        now: DateTime<Local>,
    ) -> Option<Duration> {
        if !state.store.salary.show_in_capsule {
            return None;
        }
        let snap = state.store.salary.compute_at(now);
        let ticks_1hz = matches!(snap.phase, SalaryDayPhase::Working)
            || (matches!(snap.phase, SalaryDayPhase::AfterWork)
                && state.store.salary.count_overtime);
        if ticks_1hz {
            Some(crate::shell::system_clock::next_clock_tick_wait(now, true))
        } else if matches!(snap.phase, SalaryDayPhase::BeforeWork) {
            Some(Duration::from_secs(snap.remaining_secs.max(1) as u64))
        } else {
            None
        }
    }
}

/// 将秒数格式化为自然可读时长（Zh: `2小时48分` / `3小时` / `25分钟` / `不足1分钟`；En: `2h 48m` / `3h` / `25m` / `<1m`）。
fn format_remaining(secs: i64, loc: AppLocale) -> String {
    let total = secs.max(0);
    if total < 60 {
        return l_loc(loc, "不足1分钟", "<1m").to_string();
    }
    let total_mins = total / 60;
    let h = total_mins / 60;
    let m = total_mins % 60;
    if loc.is_english() {
        return match (h, m) {
            (0, m) => format!("{m}m"),
            (h, 0) => format!("{h}h"),
            (h, m) => format!("{h}h {m}m"),
        };
    }
    match (h, m) {
        (0, m) => format!("{m}分钟"),
        (h, 0) => format!("{h}小时"),
        (h, m) => format!("{h}小时{m}分"),
    }
}

fn render_toolbox_salary(
    state: &mut ToolboxUiState,
    ui: &mut egui::Ui,
    now: DateTime<Local>,
    skin: &DesktopSkinPalette,
    s: f32,
) {
    let loc = active_locale(ui.ctx());
    let count_overtime = state.store.salary.count_overtime;
    let shift_txt = format!(
        "{}–{}",
        state.store.salary.start_time, state.store.salary.end_time
    );
    let snap = state.store.salary.compute_at(now);
    let card_r = ui.available_rect_before_wrap();

    let radius = 12.0 * s;
    let card_bg = if skin.is_dark {
        mix_tint(ios_group_fill(skin), IOS_EMERALD, 0.12)
    } else {
        Color32::from_rgb(0xF4, 0xFB, 0xF6)
    };
    let card_rim = if skin.is_dark {
        Color32::from_rgba_unmultiplied(IOS_EMERALD.r(), IOS_EMERALD.g(), IOS_EMERALD.b(), 54)
    } else {
        Color32::from_rgb(0xD3, 0xEE, 0xDB)
    };
    ui.painter().rect_filled(
        card_r.translate(Vec2::new(0.0, 1.0 * s)),
        radius,
        Color32::from_black_alpha(if skin.is_dark { 28 } else { 10 }),
    );
    ui.painter().rect_filled(card_r, radius, card_bg);
    ui.painter().rect_stroke(
        card_r,
        radius,
        Stroke::new(0.9_f32, card_rim),
        StrokeKind::Inside,
    );

    let (phase_label, phase_dot_col, is_dot_filled) = match snap.phase {
        SalaryDayPhase::Working => (
            l_loc(loc, "计薪中", "Earning"),
            Color32::from_rgb(0x16, 0xA3, 0x4A),
            true,
        ),
        SalaryDayPhase::BeforeWork => (l_loc(loc, "等待开赚", "Standby"), IOS_BLUE, false),
        SalaryDayPhase::AfterWork if count_overtime => {
            (l_loc(loc, "加班计薪", "Overtime"), IOS_ORANGE, true)
        }
        SalaryDayPhase::AfterWork => (l_loc(loc, "今日落袋", "Done"), IOS_ORANGE, false),
    };

    let left_bar_col = if skin.is_dark {
        Color32::from_rgb(0x22, 0xC5, 0x5E)
    } else {
        Color32::from_rgb(0x16, 0xA3, 0x4A)
    };
    let accent_bar = Rect::from_min_size(
        Pos2::new(card_r.left() + 6.0 * s, card_r.top() + 8.0 * s),
        Vec2::new(3.5 * s, (card_r.height() - 16.0 * s).max(16.0 * s)),
    );
    ui.painter().rect_filled(accent_bar, 1.75 * s, left_bar_col);

    let inner = Rect::from_min_max(
        Pos2::new(card_r.left() + 16.0 * s, card_r.top() + 6.5 * s),
        Pos2::new(card_r.right() - 12.0 * s, card_r.bottom() - 6.0 * s),
    );

    let emerald_ink = if skin.is_dark {
        Color32::from_rgb(0x4A, 0xDE, 0x80)
    } else {
        Color32::from_rgb(0x15, 0x80, 0x3D)
    };
    let hero_ink = if skin.is_dark {
        Color32::from_rgb(0xEC, 0xFE, 0xF3)
    } else {
        Color32::from_rgb(0x0E, 0x3A, 0x1F)
    };

    let mut open_settings = false;

    ui.allocate_new_ui(egui::UiBuilder::new().max_rect(inner), |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;

        let top_row_h = 18.0 * s;
        let bot_band_h = 25.0 * s;
        let mid_row_h = (inner.height() - top_row_h - bot_band_h - 4.0 * s).max(38.0 * s);

        // Band 1 — 顶行：左「今日已赚」+ 柔薄荷状态胶囊，右「✎ 改薪」轻中性胶囊
        split_row(
            ui,
            top_row_h,
            |ui| {
                ui.spacing_mut().item_spacing.x = 6.0 * s;
                let g_lbl = ui.painter().layout_no_wrap(
                    l_loc(loc, "今日已赚", "Earned Today").to_string(),
                    tfont_w(Surface::Panel, TypeRole::Caption, Weight::Medium, s),
                    skin.text_secondary,
                );
                let (lr, _) = ui.allocate_exact_size(
                    Vec2::new(g_lbl.size().x, top_row_h),
                    Sense::hover(),
                );
                paint_crisp_galley(
                    ui.painter(),
                    Pos2::new(lr.left(), lr.center().y - g_lbl.mesh_bounds.center().y),
                    g_lbl,
                    skin.text_secondary,
                );

                let pill_bg = if skin.is_dark {
                    mix_tint(card_bg, phase_dot_col, 0.28)
                } else if snap.phase == SalaryDayPhase::Working {
                    Color32::from_rgb(0xDC, 0xFC, 0xE7)
                } else {
                    mix_tint(card_bg, phase_dot_col, 0.14)
                };
                let pill_fg = if !skin.is_dark && snap.phase == SalaryDayPhase::Working {
                    emerald_ink
                } else {
                    ensure_contrast_over(phase_dot_col, pill_bg, 4.2)
                };
                let g_phase = ui.painter().layout_no_wrap(
                    phase_label.to_string(),
                    tfont_w(Surface::Panel, TypeRole::Caption, Weight::Bold, s * 0.94),
                    pill_fg,
                );
                let pill_h = 16.5 * s;
                let pill_w = 6.5 * s + 5.0 * s + 3.5 * s + g_phase.size().x + 6.5 * s;
                let (pr, _) = ui.allocate_exact_size(Vec2::new(pill_w, pill_h), Sense::hover());
                ui.painter().rect_filled(pr, pill_h * 0.5, pill_bg);
                let dot_c = Pos2::new(pr.left() + 8.5 * s, pr.center().y);
                if is_dot_filled {
                    ui.painter().circle_filled(dot_c, 2.3 * s, pill_fg);
                } else {
                    ui.painter()
                        .circle_stroke(dot_c, 2.2 * s, Stroke::new(1.1 * s, pill_fg));
                }
                paint_crisp_galley(
                    ui.painter(),
                    Pos2::new(
                        dot_c.x + 5.2 * s,
                        pr.center().y - g_phase.mesh_bounds.center().y,
                    ),
                    g_phase,
                    pill_fg,
                );
            },
            |ui| {
                let edit_lbl = l_loc(loc, "改薪", "Edit");
                let g_edit = ui.painter().layout_no_wrap(
                    edit_lbl.to_string(),
                    tfont_w(Surface::Panel, TypeRole::Caption, Weight::Medium, s),
                    skin.text_secondary,
                );
                let icon_sz = 10.0 * s;
                let pad_x = 7.5 * s;
                let gap_ix = 3.5 * s;
                let btn_h = 17.5 * s;
                let btn_w = pad_x * 2.0 + icon_sz + gap_ix + g_edit.size().x;
                let (br, bresp) = ui.allocate_exact_size(Vec2::new(btn_w, btn_h), Sense::click());
                let bresp = bresp.on_hover_cursor(CursorIcon::PointingHand);
                bresp.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::WidgetType::Button, true, edit_lbl)
                });
                let bg = if bresp.hovered() {
                    if skin.is_dark {
                        skin.neutral_chip_hover
                    } else {
                        Color32::from_rgb(0xDF, 0xEB, 0xE3)
                    }
                } else if skin.is_dark {
                    ios_well_fill(skin)
                } else {
                    Color32::from_rgb(0xE9, 0xF2, 0xEC)
                };
                let fg = if bresp.hovered() {
                    skin.text_primary
                } else {
                    skin.text_secondary
                };
                ui.painter().rect_filled(br, btn_h * 0.5, bg);
                ui.painter().rect_stroke(
                    br,
                    btn_h * 0.5,
                    Stroke::new(0.75_f32, card_rim),
                    StrokeKind::Inside,
                );
                paint_pencil_glyph(
                    ui.painter(),
                    Pos2::new(br.left() + pad_x + icon_sz * 0.5, br.center().y),
                    icon_sz,
                    fg,
                );
                let g_draw = ui.painter().layout_no_wrap(
                    edit_lbl.to_string(),
                    tfont_w(Surface::Panel, TypeRole::Caption, Weight::Medium, s),
                    fg,
                );
                paint_crisp_galley(
                    ui.painter(),
                    Pos2::new(
                        br.left() + pad_x + icon_sz + gap_ix,
                        br.center().y - g_draw.mesh_bounds.center().y,
                    ),
                    g_draw,
                    fg,
                );
                if bresp.clicked() {
                    open_settings = true;
                }
            },
        );

        ui.add_space(2.0 * s);

        // Band 2 — 中间双栏 Hero：左（大号深森绿累计金额 + 翠绿每秒速率） | 细竖线 | 右（左对齐日薪/时薪）
        let (mid_r, _) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), mid_row_h), Sense::hover());
        let left_col_w = (mid_r.width() * 0.56).max(120.0 * s);
        let div_x = mid_r.left() + left_col_w;

        let earned_txt = format!("¥ {:.2}", snap.earned_today);
        let rate_txt = format!("+¥{:.4}{}", snap.per_second, l_loc(loc, "/秒", "/s"));
        let max_hero_w = (left_col_w - 8.0 * s).max(80.0 * s);
        let mut g_hero = ui.painter().layout_no_wrap(
            earned_txt.clone(),
            tfont_w(Surface::Panel, TypeRole::Display, Weight::Bold, s * 0.90),
            hero_ink,
        );
        if g_hero.size().x > max_hero_w {
            g_hero = fit_single_line_galley(
                ui.painter(),
                &earned_txt,
                tfont_w(Surface::Panel, TypeRole::Numeral, Weight::Bold, s),
                hero_ink,
                max_hero_w,
            );
        }
        let g_rate = fit_single_line_galley(
            ui.painter(),
            &rate_txt,
            tfont_w(Surface::Panel, TypeRole::Footnote, Weight::Bold, s),
            emerald_ink,
            max_hero_w,
        );
        let hero_vis_h = g_hero.mesh_bounds.height().max(20.0 * s);
        let rate_vis_h = g_rate.mesh_bounds.height().max(11.0 * s);
        let left_gap = 2.5 * s;
        let left_stack_h = hero_vis_h + left_gap + rate_vis_h;
        let ly0 = mid_r.center().y - left_stack_h * 0.5;
        paint_crisp_galley(
            ui.painter(),
            Pos2::new(mid_r.left(), ly0 - g_hero.mesh_bounds.min.y),
            g_hero,
            hero_ink,
        );
        paint_crisp_galley(
            ui.painter(),
            Pos2::new(
                mid_r.left(),
                ly0 + hero_vis_h + left_gap - g_rate.mesh_bounds.min.y,
            ),
            g_rate,
            emerald_ink,
        );

        let div_half = (14.0 * s).min(mid_r.height() * 0.40);
        ui.painter().line_segment(
            [
                Pos2::new(div_x, mid_r.center().y - div_half),
                Pos2::new(div_x, mid_r.center().y + div_half),
            ],
            Stroke::new(0.9_f32, ios_divider_color(skin)),
        );

        let right_x = div_x + 12.0 * s;
        let right_w = (mid_r.right() - right_x).max(52.0 * s);
        let daily_val = format!("¥{:.1}", snap.daily_salary);
        let hourly_val = format!("¥{:.1}", snap.hourly_rate);
        let g_d_lbl = ui.painter().layout_no_wrap(
            l_loc(loc, "日薪", "Day").to_string(),
            tfont(Surface::Panel, TypeRole::Caption, s),
            skin.text_muted,
        );
        let g_h_lbl = ui.painter().layout_no_wrap(
            l_loc(loc, "时薪", "Hr").to_string(),
            tfont(Surface::Panel, TypeRole::Caption, s),
            skin.text_muted,
        );
        let lbl_col_w = g_d_lbl.size().x.max(g_h_lbl.size().x) + 6.0 * s;
        let val_max_w = (right_w - lbl_col_w).max(28.0 * s);
        let g_d_val = fit_single_line_galley(
            ui.painter(),
            &daily_val,
            tfont_w(Surface::Panel, TypeRole::Footnote, Weight::Bold, s),
            hero_ink,
            val_max_w,
        );
        let g_h_val = fit_single_line_galley(
            ui.painter(),
            &hourly_val,
            tfont_w(Surface::Panel, TypeRole::Footnote, Weight::Bold, s),
            hero_ink,
            val_max_w,
        );
        let r_line_h = g_d_val.size().y.max(13.0 * s);
        let r_gap = 4.0 * s;
        let r_stack_h = r_line_h * 2.0 + r_gap;
        let ry1_cy = mid_r.center().y - r_stack_h * 0.5 + r_line_h * 0.5;
        let ry2_cy = ry1_cy + r_line_h + r_gap;

        paint_crisp_galley(
            ui.painter(),
            Pos2::new(right_x, ry1_cy - g_d_lbl.mesh_bounds.center().y),
            g_d_lbl,
            skin.text_muted,
        );
        paint_crisp_galley(
            ui.painter(),
            Pos2::new(right_x + lbl_col_w, ry1_cy - g_d_val.mesh_bounds.center().y),
            g_d_val,
            hero_ink,
        );
        paint_crisp_galley(
            ui.painter(),
            Pos2::new(right_x, ry2_cy - g_h_lbl.mesh_bounds.center().y),
            g_h_lbl,
            skin.text_muted,
        );
        paint_crisp_galley(
            ui.painter(),
            Pos2::new(right_x + lbl_col_w, ry2_cy - g_h_val.mesh_bounds.center().y),
            g_h_val,
            hero_ink,
        );

        ui.add_space(2.0 * s);

        // Band 3 — 底部翠绿渐变进度条 + 百分比 + 班次时间与中文倒计时页脚
        let progress = snap.progress.clamp(0.0, 1.0);
        let pct_txt = format!("{:.1}%", progress * 100.0);
        let g_pct = ui.painter().layout_no_wrap(
            pct_txt,
            tfont_w(Surface::Panel, TypeRole::Caption, Weight::Bold, s),
            emerald_ink,
        );
        let pct_w = (g_pct.size().x + 2.0 * s).max(34.0 * s);
        let bar_row_h = 11.5 * s;
        let (bar_row_r, _) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), bar_row_h), Sense::hover());
        let track_h = 5.5 * s;
        let track_w = (bar_row_r.width() - pct_w - 8.0 * s).max(48.0 * s);
        let track_r = Rect::from_min_size(
            Pos2::new(bar_row_r.left(), bar_row_r.center().y - track_h * 0.5),
            Vec2::new(track_w, track_h),
        );
        let track_bg = if skin.is_dark {
            Color32::from_rgba_unmultiplied(255, 255, 255, 24)
        } else {
            Color32::from_rgb(0xDC, 0xEE, 0xE2)
        };
        ui.painter().rect_filled(track_r, track_h * 0.5, track_bg);

        let fill_w = (track_r.width() * progress).clamp(0.0, track_r.width());
        if fill_w > 0.8 {
            let fill_r = Rect::from_min_size(
                track_r.min,
                Vec2::new(fill_w.max(track_h).min(track_r.width()), track_h),
            );
            if let Some(grad) = build_rounded_vgrad_mesh(
                fill_r,
                track_h * 0.5,
                Color32::from_rgb(0x34, 0xD3, 0x69),
                Color32::from_rgb(0x10, 0xA3, 0x56),
                track_h,
                false,
            ) {
                ui.painter().add(grad);
            } else {
                ui.painter().rect_filled(fill_r, track_h * 0.5, IOS_EMERALD);
            }
        }
        paint_crisp_galley(
            ui.painter(),
            Pos2::new(
                bar_row_r.right() - g_pct.size().x,
                bar_row_r.center().y - g_pct.mesh_bounds.center().y,
            ),
            g_pct,
            emerald_ink,
        );

        ui.add_space(1.5 * s);

        let remain_line = match snap.phase {
            SalaryDayPhase::Working => {
                format!(
                    "{} {}",
                    l_loc(loc, "距下班", "Off in"),
                    format_remaining(snap.remaining_secs, loc)
                )
            }
            SalaryDayPhase::BeforeWork => {
                format!(
                    "{} {}",
                    l_loc(loc, "距上班", "Starts in"),
                    format_remaining(snap.remaining_secs, loc)
                )
            }
            SalaryDayPhase::AfterWork if count_overtime => {
                format!(
                    "{} {}",
                    l_loc(loc, "已加班", "OT"),
                    format_remaining(snap.remaining_secs, loc)
                )
            }
            SalaryDayPhase::AfterWork => l_loc(loc, "已下班 · 今日落袋", "Off work · Earned").to_string(),
        };
        let footer_h = 12.0 * s;
        let (ft_r, _) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), footer_h), Sense::hover());
        let g_shift = ui.painter().layout_no_wrap(
            shift_txt,
            tfont(Surface::Panel, TypeRole::Caption, s * 0.94),
            skin.text_muted,
        );
        let g_rem = fit_single_line_galley(
            ui.painter(),
            &remain_line,
            tfont_w(Surface::Panel, TypeRole::Caption, Weight::Bold, s * 0.94),
            emerald_ink,
            (ft_r.width() - g_shift.size().x - 8.0 * s).max(52.0 * s),
        );
        paint_crisp_galley(
            ui.painter(),
            Pos2::new(ft_r.left(), ft_r.center().y - g_shift.mesh_bounds.center().y),
            g_shift,
            skin.text_muted,
        );
        paint_crisp_galley(
            ui.painter(),
            Pos2::new(
                ft_r.right() - g_rem.size().x,
                ft_r.center().y - g_rem.mesh_bounds.center().y,
            ),
            g_rem,
            emerald_ink,
        );
    });

    if open_settings {
        state.salary_settings_open = true;
    }
}
