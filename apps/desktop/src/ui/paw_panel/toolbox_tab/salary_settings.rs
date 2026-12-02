//! 每秒收入内联薪资设置子页（iOS 内嵌分组表单：月薪与快捷档位 + 工作日/班次 + 加班/百宝袋显示开关）。

use super::super::assistant_tabs::fit_single_line_galley;
use super::super::*;
use super::ios_ui::{
    ios_group_fill, ios_mini_switch, ios_recessed_text_input, paint_ios_group_card,
    paint_ios_inset_divider, toolbox_action_chip, toolbox_pill_btn, IOS_BLUE, IOS_EMERALD,
    IOS_RED,
};
use super::ToolboxUiState;
use crate::assist::toolbox_data::{SalaryConfig, ToolboxTool};
use crate::ui::theme::{tfont, tfont_w, Surface, TypeRole, Weight};

/// 每秒收入内联薪资设置表单草稿。
#[derive(Clone, Debug)]
pub(super) struct SalaryDraft {
    pub(super) monthly_salary: String,
    pub(super) work_days_per_month: String,
    pub(super) start_time: String,
    pub(super) end_time: String,
    pub(super) count_overtime: bool,
    pub(super) focus_monthly_once: bool,
    pub(super) error: Option<String>,
}

impl SalaryDraft {
    pub(super) fn from_config(cfg: &SalaryConfig) -> Self {
        let monthly_salary = if (cfg.monthly_salary - cfg.monthly_salary.round()).abs() < 1e-4 {
            format!("{}", cfg.monthly_salary.round() as i64)
        } else {
            format!("{:.2}", cfg.monthly_salary)
        };
        let work_days_per_month =
            if (cfg.work_days_per_month - cfg.work_days_per_month.round()).abs() < 1e-4 {
                format!("{}", cfg.work_days_per_month.round() as i64)
            } else {
                format!("{:.2}", cfg.work_days_per_month)
                    .trim_end_matches('0')
                    .trim_end_matches('.')
                    .to_string()
            };
        Self {
            monthly_salary,
            work_days_per_month,
            start_time: cfg.start_time.clone(),
            end_time: cfg.end_time.clone(),
            count_overtime: cfg.count_overtime,
            focus_monthly_once: true,
            error: None,
        }
    }
}

pub(super) fn render_toolbox_salary_settings(
    state: &mut ToolboxUiState,
    ui: &mut egui::Ui,
    accent: Color32,
    skin: &DesktopSkinPalette,
    s: f32,
) -> bool {
    if state.salary_draft.is_none() {
        state.salary_draft = Some(SalaryDraft::from_config(&state.store.salary));
    }

    let form_r = ui.available_rect_before_wrap();
    paint_ios_group_card(ui.painter(), form_r, 11.0 * s, skin, s);
    let form_in = form_r.shrink2(Vec2::new(9.0 * s, 5.5 * s));

    let mut editing_text = false;
    let mut commit_cfg: Option<SalaryConfig> = None;
    let mut cancel = false;
    let mut cur_show_in_capsule = state.store.salary.show_in_capsule;
    let mut toggle_capsule_pin = false;

    if let Some(draft) = state.salary_draft.as_mut() {
        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(form_in), |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let row_h = 23.0 * s;
            let div_gap = 4.5 * s;
            let total_rows_h = row_h * 3.0 + div_gap * 2.0;
            let top_pad = ((form_in.height() - total_rows_h) * 0.5).max(0.0);
            if top_pad > 0.5 {
                ui.add_space(top_pad);
            }

            // 第 1 行：月薪(元) 输入框 + 快捷档位胶囊（8千 / 1万 / 1.5万 / 2万）
            let cur_monthly = draft.monthly_salary.trim().parse::<f64>().ok();
            let mut picked_preset: Option<&'static str> = None;
            split_row(
                ui,
                row_h,
                |ui| {
                    ui.spacing_mut().item_spacing.x = 5.0 * s;
                    let gl = ui.painter().layout_no_wrap(
                        "月薪(元)".to_string(),
                        tfont_w(Surface::Panel, TypeRole::Caption, Weight::Medium, s),
                        skin.text_secondary,
                    );
                    let (lr, _) =
                        ui.allocate_exact_size(Vec2::new(gl.size().x, row_h), Sense::hover());
                    paint_crisp_galley(
                        ui.painter(),
                        Pos2::new(lr.left(), lr.center().y - gl.mesh_bounds.center().y),
                        gl,
                        skin.text_secondary,
                    );
                    let focus_monthly = std::mem::take(&mut draft.focus_monthly_once);
                    let (focused, changed) = ios_recessed_text_input(
                        ui,
                        "paw_salary_monthly",
                        &mut draft.monthly_salary,
                        "10000",
                        70.0 * s,
                        20.0 * s,
                        focus_monthly,
                        skin,
                        s,
                    );
                    editing_text |= focused;
                    if changed {
                        draft.error = None;
                    }
                },
                |ui| {
                    ui.spacing_mut().item_spacing.x = 4.0 * s;
                    for (lbl, raw, val) in [
                        ("2万", "20000", 20_000.0_f64),
                        ("1.5万", "15000", 15_000.0_f64),
                        ("1万", "10000", 10_000.0_f64),
                        ("8千", "8000", 8_000.0_f64),
                    ] {
                        let is_active = cur_monthly.is_some_and(|v| (v - val).abs() < 0.5);
                        if toolbox_pill_btn(ui, lbl, is_active, None, IOS_EMERALD, skin, s)
                            .clicked()
                        {
                            picked_preset = Some(raw);
                        }
                    }
                },
            );
            if let Some(raw) = picked_preset {
                draft.monthly_salary = raw.to_string();
                draft.error = None;
            }

            ui.add_space(div_gap * 0.5);
            paint_ios_inset_divider(
                ui.painter(),
                form_in.left(),
                form_in.right(),
                ui.cursor().top(),
                skin,
            );
            ui.add_space(div_gap * 0.5);

            // 第 2 行：月工作日 + 上班 — 下班 时间框
            ui.allocate_ui_with_layout(
                Vec2::new(ui.available_width(), row_h),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.spacing_mut().item_spacing.x = 5.0 * s;
                    let paint_lbl = |ui: &mut egui::Ui, txt: &str| {
                        let g = ui.painter().layout_no_wrap(
                            txt.to_string(),
                            tfont_w(Surface::Panel, TypeRole::Caption, Weight::Medium, s),
                            skin.text_secondary,
                        );
                        let (r, _) =
                            ui.allocate_exact_size(Vec2::new(g.size().x, row_h), Sense::hover());
                        paint_crisp_galley(
                            ui.painter(),
                            Pos2::new(r.left(), r.center().y - g.mesh_bounds.center().y),
                            g,
                            skin.text_secondary,
                        );
                    };
                    paint_lbl(ui, "月工作日");
                    let (f_days, c_days) = ios_recessed_text_input(
                        ui,
                        "paw_salary_days",
                        &mut draft.work_days_per_month,
                        "21.75",
                        46.0 * s,
                        20.0 * s,
                        false,
                        skin,
                        s,
                    );
                    ui.add_space(5.0 * s);
                    paint_lbl(ui, "上班");
                    let (f_start, c_start) = ios_recessed_text_input(
                        ui,
                        "paw_salary_start",
                        &mut draft.start_time,
                        "09:00",
                        48.0 * s,
                        20.0 * s,
                        false,
                        skin,
                        s,
                    );
                    paint_lbl(ui, "—");
                    paint_lbl(ui, "下班");
                    let (f_end, c_end) = ios_recessed_text_input(
                        ui,
                        "paw_salary_end",
                        &mut draft.end_time,
                        "18:00",
                        48.0 * s,
                        20.0 * s,
                        false,
                        skin,
                        s,
                    );
                    editing_text |= f_days || f_start || f_end;
                    if c_days || c_start || c_end {
                        draft.error = None;
                    }
                },
            );

            ui.add_space(div_gap * 0.5);
            paint_ios_inset_divider(
                ui.painter(),
                form_in.left(),
                form_in.right(),
                ui.cursor().top(),
                skin,
            );
            ui.add_space(div_gap * 0.5);

            // 第 3 行：加班继续计薪开关（校验异常时同行以红字提示）+ 百宝袋显示 + 保存 / 取消
            let cur_ot = draft.count_overtime;
            let err_hint = draft.error.clone();
            let mut toggle_ot = false;
            let mut save_clicked = false;
            split_row(
                ui,
                row_h,
                |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0 * s;
                    if ios_mini_switch(
                        ui,
                        "paw_salary_overtime_sw",
                        cur_ot,
                        IOS_EMERALD,
                        "加班继续计薪",
                        skin,
                        s,
                    )
                    .clicked()
                    {
                        toggle_ot = true;
                    }
                    let (hint_txt, hint_col) = if let Some(err) = err_hint.as_deref() {
                        (
                            err,
                            ensure_contrast_over(IOS_RED, ios_group_fill(skin), 4.0),
                        )
                    } else {
                        ("加班继续计薪", skin.text_secondary)
                    };
                    let avail_hint_w = (ui.available_width() - 4.0 * s).max(40.0 * s);
                    let gh = fit_single_line_galley(
                        ui.painter(),
                        hint_txt,
                        tfont(Surface::Panel, TypeRole::Caption, s),
                        hint_col,
                        avail_hint_w,
                    );
                    let (hr, _) =
                        ui.allocate_exact_size(Vec2::new(gh.size().x, row_h), Sense::hover());
                    paint_crisp_galley(
                        ui.painter(),
                        Pos2::new(hr.left(), hr.center().y - gh.mesh_bounds.center().y),
                        gh,
                        hint_col,
                    );
                    if err_hint.is_none() && ui.available_width() >= 86.0 * s {
                        ui.add_space(6.0 * s);
                        if ios_mini_switch(
                            ui,
                            "paw_salary_capsule_sw",
                            cur_show_in_capsule,
                            IOS_EMERALD,
                            "百宝袋显示",
                            skin,
                            s,
                        )
                        .clicked()
                        {
                            toggle_capsule_pin = true;
                        }
                        let gc = fit_single_line_galley(
                            ui.painter(),
                            "百宝袋显示",
                            tfont(Surface::Panel, TypeRole::Caption, s),
                            skin.text_secondary,
                            (ui.available_width() - 2.0 * s).max(28.0 * s),
                        );
                        let (cr, _) =
                            ui.allocate_exact_size(Vec2::new(gc.size().x, row_h), Sense::hover());
                        paint_crisp_galley(
                            ui.painter(),
                            Pos2::new(cr.left(), cr.center().y - gc.mesh_bounds.center().y),
                            gc,
                            skin.text_secondary,
                        );
                    }
                },
                |ui| {
                    ui.spacing_mut().item_spacing.x = 5.0 * s;
                    if toolbox_action_chip(ui, "保存", true, IOS_BLUE, skin, s).clicked() {
                        save_clicked = true;
                    }
                    if toolbox_action_chip(ui, "取消", false, accent, skin, s).clicked() {
                        cancel = true;
                    }
                },
            );

            if toggle_ot {
                draft.count_overtime = !draft.count_overtime;
            }
            if toggle_capsule_pin {
                cur_show_in_capsule = !cur_show_in_capsule;
            }
            if save_clicked {
                let parsed_monthly = draft.monthly_salary.trim().parse::<f64>().ok();
                let parsed_days = draft.work_days_per_month.trim().parse::<f64>().ok();
                let parsed_start = SalaryConfig::parse_hhmm_secs(&draft.start_time);
                let parsed_end = SalaryConfig::parse_hhmm_secs(&draft.end_time);
                match (parsed_monthly, parsed_days, parsed_start, parsed_end) {
                    (Some(m), _, _, _)
                        if !m.is_finite() || !(100.0..=10_000_000.0).contains(&m) =>
                    {
                        draft.error = Some("月薪需在 100–1000万 之间".into());
                    }
                    (None, _, _, _) => {
                        draft.error = Some("请输入有效月薪".into());
                    }
                    (_, Some(d), _, _) if !d.is_finite() || !(1.0..=31.0).contains(&d) => {
                        draft.error = Some("工作日需在 1–31 之间".into());
                    }
                    (_, None, _, _) => {
                        draft.error = Some("请输入有效工作日".into());
                    }
                    (_, _, None, _) | (_, _, _, None) => {
                        draft.error = Some("时间格式需为 HH:MM（支持 24:00 与跨夜）".into());
                    }
                    (Some(_), Some(_), Some(st), Some(et))
                        if SalaryConfig::shift_span_secs(st, et).is_none() =>
                    {
                        draft.error = Some("班次时长至少需 10 分钟".into());
                    }
                    (Some(m), Some(d), Some(st), Some(et)) => {
                        let mut next = SalaryConfig {
                            monthly_salary: m,
                            work_days_per_month: d,
                            start_time: SalaryConfig::format_hhmm(st),
                            end_time: SalaryConfig::format_hhmm(et),
                            count_overtime: draft.count_overtime,
                            show_in_capsule: cur_show_in_capsule,
                        };
                        next.sanitize();
                        commit_cfg = Some(next);
                    }
                }
            }
        });
    }

    if toggle_capsule_pin && commit_cfg.is_none() {
        state.set_pinned_in_capsule(ToolboxTool::Salary, cur_show_in_capsule);
    }
    if let Some(cfg) = commit_cfg {
        state.store.salary = cfg;
        state.salary_settings_open = false;
        state.salary_draft = None;
        state.mark_dirty_now(true);
    } else if cancel {
        state.salary_settings_open = false;
        state.salary_draft = None;
    }

    editing_text
}
