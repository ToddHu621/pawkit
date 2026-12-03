//! AI 额度 86pt 双栏主卡片：左侧主环与窗口元信息、多池切换胶囊、右侧明细列与套餐徽章。

use super::super::assistant_tabs::{fit_single_line_galley, mix_tint};
use super::super::*;
use super::model::{
    build_right_detail_model_with_primary, collect_weekly_switch_options,
    format_primary_window_title, format_reset_schedule, hero_ring_metrics_for_window,
    resolve_active_primary_window, DetailMetricRow, RightDetailModel,
};
use super::provider_logo::quota_semantic_color;
use super::rings::{paint_hero_quota_ring, quota_compact_chip};
use super::{fit_label_to_px, quota_text_line};
use crate::assist::ai_quota::{
    format_money, format_reset_countdown, AiAccount, AiAccountStatus, AiDisplayMode,
};
use crate::ui::settings_view::SettingsSection;
use crate::ui::theme::{tfont, tfont_w, Surface, TypeRole};

impl PawPanelState {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_ai_account_bento(
        &mut self,
        ui: &mut egui::Ui,
        skin: &DesktopSkinPalette,
        s: f32,
        now_ts: i64,
        acc: &AiAccount,
        mode: AiDisplayMode,
        status: Option<&AiAccountStatus>,
        close_now: &mut bool,
        out: &mut PawFrameOutput,
    ) {
        let avail_w = ui.available_width().max(200.0 * s);
        let body_h = 86.0 * s;
        let (body_rect, _) = ui.allocate_exact_size(Vec2::new(avail_w, body_h), Sense::hover());

        let outer_radius = (31.5 * s).min(body_h * 0.40);
        let ring_left = body_rect.left() + 3.0 * s;
        let ring_center = Pos2::new(ring_left + outer_radius, body_rect.center().y);
        let ring_hit_rect = Rect::from_center_size(ring_center, Vec2::splat(outer_radius * 2.0));

        let min_div_x = body_rect.left() + outer_radius * 2.0 + 110.0 * s;
        let max_div_x = body_rect.right() - 114.0 * s;
        let ideal_div_x = body_rect.left() + body_rect.width() * 0.58;
        let div_x = if min_div_x <= max_div_x {
            ideal_div_x.clamp(min_div_x, max_div_x)
        } else {
            ideal_div_x
        };

        // 居中 1px 清晰竖向分隔线（深浅皮肤均有稳定柔对比度，上下各内收 10pt）
        let divider_col = mix_tint(
            skin.surface,
            skin.text_muted,
            if skin.is_dark { 0.24 } else { 0.22 },
        );
        ui.painter().line_segment(
            [
                Pos2::new(div_x, body_rect.top() + 10.0 * s),
                Pos2::new(div_x, body_rect.bottom() - 10.0 * s),
            ],
            Stroke::new(1.0_f32, divider_col),
        );

        let meta_left = (ring_center.x + outer_radius + 10.0 * s).min(div_x - 16.0 * s);
        let meta_right = (div_x - 8.0 * s).max(meta_left + 12.0 * s);
        let right_left = (div_x + 12.0 * s).min(body_rect.right() - 24.0 * s);
        let right_right = (body_rect.right() - 2.0 * s).max(right_left + 12.0 * s);

        let brand_rgb = acc.effective_rgb();

        match status.unwrap_or(&AiAccountStatus::Loading) {
            AiAccountStatus::Loading => {
                let arc_col = quota_semantic_color(0.0, brand_rgb, skin);
                paint_hero_quota_ring(
                    ui.painter(),
                    ring_center,
                    outer_radius,
                    5.0 * s,
                    0.0,
                    arc_col,
                    false,
                    skin,
                    s,
                    "…",
                    "读取中",
                );
                let _ = paint_left_meta_block(
                    ui,
                    Rect::from_min_max(
                        Pos2::new(meta_left, body_rect.top()),
                        Pos2::new(meta_right, body_rect.bottom()),
                    ),
                    acc.display_name(),
                    "",
                    "正在安全同步最新额度…",
                    None,
                    None,
                    brand_rgb,
                    skin,
                    s,
                );
                let loading_model = RightDetailModel {
                    title: "同步状态",
                    rows: vec![
                        DetailMetricRow {
                            label: "渠道".to_string(),
                            value: acc.provider.label().to_string(),
                            alert_used_pct: None,
                            select_window_label: None,
                        },
                        DetailMetricRow {
                            label: "状态".to_string(),
                            value: "读取中…".to_string(),
                            alert_used_pct: None,
                            select_window_label: None,
                        },
                    ],
                };
                let _ = render_right_detail_column(
                    ui,
                    Rect::from_min_max(
                        Pos2::new(right_left, body_rect.top()),
                        Pos2::new(right_right, body_rect.bottom()),
                    ),
                    &loading_model,
                    brand_rgb,
                    skin,
                    s,
                );
            }
            AiAccountStatus::Error(err_msg) => {
                let alert_red =
                    ensure_contrast_over(Color32::from_rgb(0xEF, 0x44, 0x44), skin.surface, 3.2);
                paint_hero_quota_ring(
                    ui.painter(),
                    ring_center,
                    outer_radius,
                    5.0 * s,
                    0.0,
                    alert_red,
                    true,
                    skin,
                    s,
                    "!",
                    "需关注",
                );
                let _ = paint_left_meta_block(
                    ui,
                    Rect::from_min_max(
                        Pos2::new(meta_left, body_rect.top()),
                        Pos2::new(meta_right, body_rect.bottom()),
                    ),
                    acc.display_name(),
                    "",
                    err_msg,
                    None,
                    None,
                    brand_rgb,
                    skin,
                    s,
                );
                let right_rect = Rect::from_min_max(
                    Pos2::new(right_left, body_rect.top()),
                    Pos2::new(right_right, body_rect.bottom()),
                );
                let block_h = 46.0 * s;
                let block_rect = Rect::from_min_size(
                    Pos2::new(right_rect.left(), right_rect.center().y - block_h * 0.5),
                    Vec2::new(right_rect.width(), block_h),
                );
                ui.allocate_new_ui(egui::UiBuilder::new().max_rect(block_rect), |ui| {
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 7.0 * s;
                        quota_text_line(
                            ui,
                            "同步异常",
                            tfont_w(Surface::Panel, TypeRole::Callout, Weight::Medium, s),
                            skin.text_secondary,
                        );
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0 * s;
                            if quota_compact_chip(ui, "重试", false, s).clicked() {
                                self.ai_refresh_feedback_until =
                                    Some(Instant::now() + Duration::from_millis(1200));
                                out.commands.push(StageCommand::RefreshAiQuota);
                            }
                            if quota_compact_chip(ui, "检查配置", false, s).clicked() {
                                out.commands.push(StageCommand::OpenSettingsSection(
                                    SettingsSection::AiQuota,
                                ));
                                *close_now = true;
                            }
                        });
                    });
                });
            }
            AiAccountStatus::Live(snap) | AiAccountStatus::Stale { snapshot: snap, .. } => {
                let stale_reason = match status {
                    Some(AiAccountStatus::Stale { reason, .. }) => Some(reason.as_str()),
                    _ => None,
                };
                let selected_win_label = self.effective_ai_selected_window(acc);
                let primary_win = resolve_active_primary_window(&snap.windows, selected_win_label);
                let (ring_frac, ring_used_pct, center_main, center_sub, depleted) =
                    hero_ring_metrics_for_window(primary_win, snap, acc, mode);
                let arc_col = quota_semantic_color(ring_used_pct, brand_rgb, skin);

                let ring_resp = ui
                    .interact(
                        ring_hit_rect,
                        ui.id().with(("ai_quota_hero_ring", &acc.id)),
                        Sense::click(),
                    )
                    .on_hover_cursor(CursorIcon::PointingHand);
                ring_resp.widget_info(|| {
                    egui::WidgetInfo::labeled(
                        egui::WidgetType::Button,
                        true,
                        match mode {
                            AiDisplayMode::Remaining => "切换为已用额度",
                            AiDisplayMode::Used => "切换为可用额度",
                        },
                    )
                });
                if ring_resp.clicked() {
                    out.commands.push(StageCommand::ToggleAiQuotaDisplayMode);
                }

                let stroke_w = if ring_resp.hovered() {
                    5.3 * s
                } else {
                    5.0 * s
                };
                paint_hero_quota_ring(
                    ui.painter(),
                    ring_center,
                    outer_radius,
                    stroke_w,
                    ring_frac,
                    arc_col,
                    depleted,
                    skin,
                    s,
                    &center_main,
                    &center_sub,
                );

                // 中央核心元信息：主窗口标题 + 轻染套餐徽章 + 重置时间 + 次窗口细进度条或周额度池切换胶囊
                let secondary_win = if snap.local_tokens.is_some() && snap.windows.len() >= 2 {
                    primary_win.and_then(|primary| {
                        snap.windows
                            .iter()
                            .find(|w| !std::ptr::eq(*w, primary))
                            .map(|w| SecondaryWindowBar {
                                label: w.label.as_str(),
                                shown_pct: w.display_pct(mode).clamp(0.0, 100.0),
                                used_pct: w.used_pct(),
                            })
                    })
                } else {
                    None
                };
                let weekly_opts = collect_weekly_switch_options(&snap.windows);
                let weekly_switcher = primary_win.filter(|_| weekly_opts.len() >= 2).map(|pw| {
                    WeeklyPoolSwitcher {
                        options: weekly_opts
                            .iter()
                            .map(|(w, short)| (w.label.as_str(), short.clone()))
                            .collect(),
                        active_window_label: pw.label.as_str(),
                    }
                });

                let (meta_title, meta_sub) = if let Some(win) = primary_win {
                    let title = format_primary_window_title(win);
                    let sched = format_reset_schedule(win.reset_at_ts, now_ts);
                    let sub = if !sched.is_empty() {
                        sched
                    } else {
                        let cd = format_reset_countdown(win.reset_at_ts, now_ts);
                        if !cd.is_empty() {
                            cd
                        } else if let Some(reason) = stale_reason {
                            format!("缓存：{reason}")
                        } else {
                            "持续滚动周期".to_string()
                        }
                    };
                    (title, sub)
                } else if let Some(wallet) = &snap.wallet {
                    let sub = if wallet.unlimited {
                        "无限额度令牌".to_string()
                    } else if wallet.remaining < 0.0 {
                        "余额欠费 · 请充值".to_string()
                    } else if wallet.remaining <= 0.0 {
                        "余额已耗尽".to_string()
                    } else {
                        format!(
                            "满额基准 {}",
                            format_money(&wallet.currency_symbol, acc.target_balance)
                        )
                    };
                    (acc.display_name().to_string(), sub)
                } else if snap.local_tokens.is_some() {
                    (acc.display_name().to_string(), "纯本地统计".to_string())
                } else {
                    (
                        acc.display_name().to_string(),
                        stale_reason
                            .map(|r| format!("缓存：{r}"))
                            .unwrap_or_else(|| "已同步".to_string()),
                    )
                };

                let left_selected = paint_left_meta_block(
                    ui,
                    Rect::from_min_max(
                        Pos2::new(meta_left, body_rect.top()),
                        Pos2::new(meta_right, body_rect.bottom()),
                    ),
                    &meta_title,
                    snap.plan.trim(),
                    &meta_sub,
                    secondary_win,
                    weekly_switcher,
                    brand_rgb,
                    skin,
                    s,
                );

                // 右栏明细（Case A/B/C/D）；多窗口行可点击直接切入左环聚焦查看
                let detail_model = build_right_detail_model_with_primary(acc, snap, mode, primary_win);
                let right_selected = render_right_detail_column(
                    ui,
                    Rect::from_min_max(
                        Pos2::new(right_left, body_rect.top()),
                        Pos2::new(right_right, body_rect.bottom()),
                    ),
                    &detail_model,
                    brand_rgb,
                    skin,
                    s,
                );
                if let Some(next_label) = left_selected.or(right_selected) {
                    self.ai_selected_window_by_account
                        .insert(acc.id.clone(), next_label.clone());
                    out.commands.push(StageCommand::SelectAiQuotaWindow {
                        account_id: acc.id.clone(),
                        window_label: next_label,
                    });
                    ui.ctx().request_repaint();
                }
            }
        }
    }
}

struct SecondaryWindowBar<'a> {
    label: &'a str,
    shown_pct: f32,
    used_pct: f32,
}

struct WeeklyPoolSwitcher<'a> {
    options: Vec<(&'a str, String)>,
    active_window_label: &'a str,
}

/// 在大圆环右侧垂直居中绘制核心窗口元信息：
/// - 第 1 行：主窗口标题 +（空间足够时）5.5pt 间距 + 17pt 轻染套餐徽章；
/// - 第 2 行：柔和重置日程（Footnote）；
/// - 第 3 行（可选）：优先展示次级进度条或同周期多池切换胶囊（如 `Claude/GPT` / `Gemini`）；
///   若均无需展示且主标题放不下同行徽章，则将轻染套餐徽章排至第 3 行避免标题截断。
#[allow(clippy::too_many_arguments)]
fn paint_left_meta_block(
    ui: &mut egui::Ui,
    bounds: Rect,
    title: &str,
    plan: &str,
    subtitle: &str,
    secondary_win: Option<SecondaryWindowBar<'_>>,
    weekly_switcher: Option<WeeklyPoolSwitcher<'_>>,
    brand_rgb: [u8; 3],
    skin: &DesktopSkinPalette,
    s: f32,
) -> Option<String> {
    let avail_w = bounds.width().max(24.0 * s);
    let show_sec = secondary_win.is_some() && avail_w >= 90.0 * s;
    let show_switcher = !show_sec
        && weekly_switcher
            .as_ref()
            .is_some_and(|sw| sw.options.len() >= 2);
    let plan_trimmed = plan.trim();
    let has_plan = !plan_trimmed.is_empty();
    let reserved_for_plan = if has_plan {
        let probe = ui.painter().layout_no_wrap(
            plan_trimmed.to_string(),
            tfont(Surface::Panel, TypeRole::Caption, s),
            skin.text_primary,
        );
        (probe.size().x + 12.0 * s).min(60.0 * s) + 5.5 * s
    } else {
        0.0
    };
    let pick_title_font = |limit_w: f32| -> (FontId, bool) {
        for font in [
            tfont_w(Surface::Panel, TypeRole::Headline, Weight::Bold, s),
            tfont_w(Surface::Panel, TypeRole::Body, Weight::Bold, s),
            tfont_w(Surface::Panel, TypeRole::Callout, Weight::Medium, s),
        ] {
            let probe = ui.painter().layout_no_wrap(
                title.to_string(),
                font.clone(),
                skin.text_primary,
            );
            if probe.size().x <= limit_w {
                return (font, true);
            }
        }
        (
            tfont_w(Surface::Panel, TypeRole::Callout, Weight::Medium, s),
            false,
        )
    };
    let max_inline_title_w = (avail_w - reserved_for_plan).max(42.0 * s);
    let (inline_font, fits_inline) = pick_title_font(max_inline_title_w);
    let show_inline_plan = has_plan && fits_inline;
    let plan_on_own_row = has_plan && !show_sec && !show_switcher && !fits_inline;
    let (title_font, max_title_w) = if show_inline_plan {
        (inline_font, max_inline_title_w)
    } else {
        let (full_font, _) = pick_title_font(avail_w);
        (full_font, avail_w)
    };

    let row1_h = 18.5 * s;
    let has_row3 = show_sec || show_switcher || plan_on_own_row;
    let gap_y = if has_row3 { 4.0 * s } else { 5.0 * s };
    let row2_h = 14.5 * s;
    let row3_gap = if show_sec {
        6.0 * s
    } else if show_switcher || plan_on_own_row {
        5.0 * s
    } else {
        0.0
    };
    let row3_h = if show_sec {
        13.0 * s
    } else if show_switcher || plan_on_own_row {
        17.0 * s
    } else {
        0.0
    };
    let total_h = row1_h + gap_y + row2_h + row3_gap + row3_h;
    let block_rect = Rect::from_min_size(
        Pos2::new(bounds.left(), bounds.center().y - total_h * 0.5),
        Vec2::new(avail_w, total_h),
    );

    let mut clicked_window: Option<String> = None;

    ui.allocate_new_ui(egui::UiBuilder::new().max_rect(block_rect), |ui| {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;

            // Row 1: 主标题 +（空间足够时同行）轻染套餐徽章
            ui.allocate_ui_with_layout(
                Vec2::new(ui.available_width(), row1_h),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.spacing_mut().item_spacing.x = 5.5 * s;
                    let title_g = fit_label_to_px(
                        ui,
                        title,
                        title_font,
                        max_title_w,
                        skin.text_primary,
                    );
                    let (tr, _) = ui.allocate_exact_size(
                        Vec2::new(title_g.size().x, row1_h),
                        Sense::hover(),
                    );
                    paint_crisp_galley(
                        ui.painter(),
                        Pos2::new(tr.left(), tr.center().y - title_g.mesh_bounds.center().y),
                        title_g,
                        skin.text_primary,
                    );

                    if show_inline_plan && ui.available_width() >= 24.0 * s {
                        paint_plan_badge(ui, plan_trimmed, brand_rgb, skin, s);
                    }
                },
            );

            ui.add_space(gap_y);

            // Row 2: 重置时间 / 副标题
            let g_sub = fit_single_line_galley(
                ui.painter(),
                subtitle,
                tfont(Surface::Panel, TypeRole::Footnote, s),
                skin.text_secondary,
                ui.available_width().max(24.0 * s),
            );
            let (sr, _) = ui.allocate_exact_size(Vec2::new(g_sub.size().x, row2_h), Sense::hover());
            paint_crisp_galley(
                ui.painter(),
                Pos2::new(sr.left(), sr.center().y - g_sub.mesh_bounds.center().y),
                g_sub,
                skin.text_secondary,
            );

            // Row 3A: 多周额度池切换胶囊（如 Claude/GPT / Gemini）
            if let Some(sw) = weekly_switcher.filter(|_| show_switcher) {
                ui.add_space(row3_gap);
                ui.allocate_ui_with_layout(
                    Vec2::new(ui.available_width(), row3_h),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        clicked_window =
                            paint_weekly_pool_switcher(ui, &sw, row3_h, brand_rgb, skin, s);
                    },
                );
            }

            // Row 3B (无切换条的长主标题场景): 轻染套餐徽章独立成行，不挤压主标题宽度
            if plan_on_own_row {
                ui.add_space(row3_gap);
                ui.allocate_ui_with_layout(
                    Vec2::new(ui.available_width(), row3_h),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        paint_plan_badge(ui, plan_trimmed, brand_rgb, skin, s);
                    },
                );
            }

            // Row 3C (可选): 次级窗口细进度条
            if let Some(sec) = secondary_win.filter(|_| show_sec) {
                ui.add_space(row3_gap);
                let (bar_row, _) = ui.allocate_exact_size(
                    Vec2::new(ui.available_width(), row3_h),
                    Sense::hover(),
                );
                let painter = ui.painter();
                let lbl_g = fit_label_to_px(
                    ui,
                    sec.label,
                    tfont_w(Surface::Panel, TypeRole::Caption, Weight::Regular, s),
                    (bar_row.width() * 0.34).max(20.0 * s),
                    skin.text_muted,
                );
                let pct_txt = format!("{:.0}%", sec.shown_pct.round());
                let pct_g = painter.layout_no_wrap(
                    pct_txt,
                    tfont(Surface::Panel, TypeRole::Caption, s),
                    skin.text_secondary,
                );
                paint_crisp_galley(
                    painter,
                    Pos2::new(
                        bar_row.left(),
                        bar_row.center().y - lbl_g.mesh_bounds.center().y,
                    ),
                    lbl_g.clone(),
                    skin.text_muted,
                );
                paint_crisp_galley(
                    painter,
                    Pos2::new(
                        bar_row.right() - pct_g.size().x,
                        bar_row.center().y - pct_g.mesh_bounds.center().y,
                    ),
                    pct_g.clone(),
                    skin.text_secondary,
                );
                let track_left = bar_row.left() + lbl_g.size().x + 5.5 * s;
                let track_right = bar_row.right() - pct_g.size().x - 5.5 * s;
                if track_right > track_left + 12.0 * s {
                    let bar_col = quota_semantic_color(sec.used_pct, brand_rgb, skin);
                    let track_col = mix_tint(
                        skin.surface,
                        bar_col,
                        if skin.is_dark { 0.22 } else { 0.16 },
                    );
                    let rail = Rect::from_min_max(
                        Pos2::new(track_left, bar_row.center().y - 1.75 * s),
                        Pos2::new(track_right, bar_row.center().y + 1.75 * s),
                    );
                    let r = rail.height() * 0.5;
                    painter.rect_filled(
                        rail,
                        r,
                        Color32::from_rgb(track_col.r(), track_col.g(), track_col.b()),
                    );
                    let frac = (sec.shown_pct / 100.0).clamp(0.0, 1.0);
                    if frac > 0.005 {
                        let fill_w = (rail.width() * frac).max(rail.height()).min(rail.width());
                        painter.rect_filled(
                            Rect::from_min_size(rail.min, Vec2::new(fill_w, rail.height())),
                            r,
                            bar_col,
                        );
                    }
                }
            }
        });
    });

    clicked_window
}

/// 左栏第 3 行周额度池切换胶囊（例如 `[Claude/GPT]` `[Gemini]`）：
/// 空间足够时并排展示全部周池，超宽时自动降级为紧凑 `‹ 池名 ›` 轮切控件，确保零溢出。
fn paint_weekly_pool_switcher(
    ui: &mut egui::Ui,
    sw: &WeeklyPoolSwitcher<'_>,
    row_h: f32,
    brand_rgb: [u8; 3],
    skin: &DesktopSkinPalette,
    s: f32,
) -> Option<String> {
    let brand_col = Color32::from_rgb(brand_rgb[0], brand_rgb[1], brand_rgb[2]);
    let active_bg_raw = mix_tint(
        skin.surface,
        brand_col,
        if skin.is_dark { 0.26 } else { 0.15 },
    );
    let active_bg = Color32::from_rgb(active_bg_raw.r(), active_bg_raw.g(), active_bg_raw.b());
    let active_fg = if skin.is_dark {
        ensure_contrast_over(mix_tint(brand_col, Color32::WHITE, 0.28), active_bg, 4.5)
    } else {
        ensure_contrast_over(brand_col, active_bg, 4.5)
    };

    let pad_x = 5.5 * s;
    let gap_x = 4.5 * s;
    let avail = ui.available_width().max(48.0 * s);
    let mut chip_widths = Vec::with_capacity(sw.options.len());
    for (win_label, short) in &sw.options {
        let active = *win_label == sw.active_window_label;
        let font = tfont_w(
            Surface::Panel,
            TypeRole::Caption,
            if active { Weight::Bold } else { Weight::Regular },
            s,
        );
        let tw = ui
            .painter()
            .layout_no_wrap(short.clone(), font, skin.text_primary)
            .size()
            .x;
        chip_widths.push(tw + pad_x * 2.0 + 0.5);
    }
    let total_w: f32 =
        chip_widths.iter().sum::<f32>() + (sw.options.len().saturating_sub(1) as f32) * gap_x;

    let mut picked: Option<String> = None;
    ui.spacing_mut().item_spacing.x = gap_x;

    if total_w <= avail + 0.5 {
        for ((win_label, short), chip_w) in sw.options.iter().zip(chip_widths.into_iter()) {
            let active = *win_label == sw.active_window_label;
            let (rect, resp) = ui.allocate_exact_size(Vec2::new(chip_w, row_h), Sense::click());
            let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
            resp.widget_info(|| {
                egui::WidgetInfo::selected(
                    egui::WidgetType::SelectableLabel,
                    true,
                    active,
                    short,
                )
            });
            if ui.is_rect_visible(rect) {
                let bg = if active {
                    active_bg
                } else if resp.hovered() {
                    skin.neutral_chip_hover
                } else {
                    skin.neutral_chip
                };
                let fg = if active {
                    active_fg
                } else if resp.hovered() {
                    skin.text_primary
                } else {
                    skin.text_secondary
                };
                let font = tfont_w(
                    Surface::Panel,
                    TypeRole::Caption,
                    if active { Weight::Bold } else { Weight::Regular },
                    s,
                );
                let g = ui.painter().layout_no_wrap(short.clone(), font, fg);
                ui.painter().rect_filled(
                    rect,
                    row_h * 0.5,
                    Color32::from_rgb(bg.r(), bg.g(), bg.b()),
                );
                paint_crisp_galley(
                    ui.painter(),
                    rect.center() - g.mesh_bounds.center().to_vec2(),
                    g,
                    fg,
                );
            }
            if resp.clicked() {
                picked = Some((*win_label).to_string());
            }
        }
        return picked;
    }

    // 超宽降级：紧凑 `‹ 池名 ›` 轮切控件
    let cur_idx = sw
        .options
        .iter()
        .position(|(lbl, _)| *lbl == sw.active_window_label)
        .unwrap_or(0);
    let n = sw.options.len();
    let btn_w = 17.0 * s;
    let paint_arrow = |ui: &mut egui::Ui, glyph: &str, name: &str| -> bool {
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(btn_w, row_h), Sense::click());
        let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, name));
        if ui.is_rect_visible(rect) {
            let bg = if resp.hovered() {
                skin.neutral_chip_hover
            } else {
                skin.neutral_chip
            };
            let fg = if resp.hovered() {
                skin.text_primary
            } else {
                skin.text_secondary
            };
            ui.painter().rect_filled(
                rect,
                row_h * 0.5,
                Color32::from_rgb(bg.r(), bg.g(), bg.b()),
            );
            let g = ui.painter().layout_no_wrap(
                glyph.to_string(),
                tfont_w(Surface::Panel, TypeRole::Caption, Weight::Bold, s),
                fg,
            );
            paint_crisp_galley(
                ui.painter(),
                rect.center() - g.mesh_bounds.center().to_vec2(),
                g,
                fg,
            );
        }
        resp.clicked()
    };
    if paint_arrow(ui, "‹", "上一个周额度池") {
        picked = Some(sw.options[(cur_idx + n - 1) % n].0.to_string());
    }
    let label_max_w = (avail - btn_w * 2.0 - gap_x * 2.0 - pad_x * 2.0).max(20.0 * s);
    let badge_txt = format!("{} {}/{}", sw.options[cur_idx].1, cur_idx + 1, n);
    let g = fit_label_to_px(
        ui,
        &badge_txt,
        tfont_w(Surface::Panel, TypeRole::Caption, Weight::Bold, s),
        label_max_w,
        active_fg,
    );
    let (pill_rect, pill_resp) =
        ui.allocate_exact_size(Vec2::new(g.size().x + pad_x * 2.0, row_h), Sense::click());
    let pill_resp = pill_resp.on_hover_cursor(CursorIcon::PointingHand);
    pill_resp.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "切换周额度池")
    });
    if ui.is_rect_visible(pill_rect) {
        ui.painter().rect_filled(pill_rect, row_h * 0.5, active_bg);
        paint_crisp_galley(
            ui.painter(),
            pill_rect.center() - g.mesh_bounds.center().to_vec2(),
            g,
            active_fg,
        );
    }
    if pill_resp.clicked() && picked.is_none() {
        picked = Some(sw.options[(cur_idx + 1) % n].0.to_string());
    }
    if paint_arrow(ui, "›", "下一个周额度池") && picked.is_none() {
        picked = Some(sw.options[(cur_idx + 1) % n].0.to_string());
    }
    picked
}

/// 在右栏垂直居中绘制柔和节标题 + 最多 4 行键值明细（右对齐等宽数字，按行数自适应行高稳锁 86pt 卡片内）。
/// 若用户点击了带有 `select_window_label` 的窗口明细行，返回对应窗口标签以切入左环聚焦展示。
fn render_right_detail_column(
    ui: &mut egui::Ui,
    bounds: Rect,
    model: &RightDetailModel,
    brand_rgb: [u8; 3],
    skin: &DesktopSkinPalette,
    s: f32,
) -> Option<String> {
    let row_cnt = model.rows.len().min(4);
    let (header_h, header_gap, row_h, key_role, val_role) = match row_cnt {
        0..=2 => (
            15.0 * s,
            6.5 * s,
            19.0 * s,
            TypeRole::Footnote,
            TypeRole::Body,
        ),
        3 => (
            14.0 * s,
            4.5 * s,
            17.5 * s,
            TypeRole::Footnote,
            TypeRole::Callout,
        ),
        _ => (
            13.5 * s,
            3.0 * s,
            15.5 * s,
            TypeRole::Caption,
            TypeRole::Footnote,
        ),
    };
    let total_h = header_h
        + if row_cnt > 0 {
            header_gap + row_cnt as f32 * row_h
        } else {
            0.0
        };
    let block_rect = Rect::from_min_size(
        Pos2::new(bounds.left(), bounds.center().y - total_h * 0.5),
        Vec2::new(bounds.width().max(32.0 * s), total_h),
    );

    let mut clicked_window: Option<String> = None;

    ui.allocate_new_ui(egui::UiBuilder::new().max_rect(block_rect), |ui| {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let hdr_g = fit_single_line_galley(
                ui.painter(),
                model.title,
                tfont_w(Surface::Panel, TypeRole::Body, Weight::Bold, s),
                skin.text_secondary,
                ui.available_width(),
            );
            let (hr, _) = ui.allocate_exact_size(
                Vec2::new(hdr_g.size().x, header_h),
                Sense::hover(),
            );
            paint_crisp_galley(
                ui.painter(),
                Pos2::new(hr.left(), hr.center().y - hdr_g.mesh_bounds.center().y),
                hdr_g,
                skin.text_secondary,
            );

            if row_cnt > 0 {
                ui.add_space(header_gap);
            }

            let row_w = ui.available_width().max(32.0 * s);
            for row in model.rows.iter().take(4) {
                let clickable = row.select_window_label.is_some();
                let (row_rect, mut row_resp) = ui.allocate_exact_size(
                    Vec2::new(row_w, row_h),
                    if clickable { Sense::click() } else { Sense::hover() },
                );
                if clickable {
                    row_resp = row_resp.on_hover_cursor(CursorIcon::PointingHand);
                    row_resp.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &row.label)
                    });
                    if row_resp.hovered() && ui.is_rect_visible(row_rect) {
                        ui.painter().rect_filled(
                            row_rect.expand2(Vec2::new(2.5 * s, 0.0)),
                            4.0 * s,
                            skin.hover_fill,
                        );
                    }
                    if row_resp.clicked() {
                        clicked_window = row.select_window_label.clone();
                    }
                }
                let val_col = match row.alert_used_pct {
                    Some(used) => quota_semantic_color(used, brand_rgb, skin),
                    None => skin.text_primary,
                };
                let key_col = if clickable && row_resp.hovered() {
                    skin.text_primary
                } else {
                    skin.text_secondary
                };
                let val_max_w = (row_rect.width() * 0.45).max(28.0 * s);
                let val_font = tfont_w(Surface::Panel, val_role, Weight::Bold, s);
                let mut g_val = ui
                    .painter()
                    .layout_no_wrap(row.value.clone(), val_font, val_col);
                if g_val.size().x > val_max_w {
                    let fallback = tfont(Surface::Panel, TypeRole::Caption, s);
                    g_val = fit_single_line_galley(
                        ui.painter(),
                        &row.value,
                        fallback,
                        val_col,
                        val_max_w,
                    );
                }
                let key_max_w = (row_rect.width() - g_val.size().x - 6.0 * s).max(24.0 * s);
                let g_key = fit_single_line_galley(
                    ui.painter(),
                    &row.label,
                    tfont(Surface::Panel, key_role, s),
                    key_col,
                    key_max_w,
                );
                paint_crisp_galley(
                    ui.painter(),
                    Pos2::new(
                        row_rect.left(),
                        row_rect.center().y - g_key.mesh_bounds.center().y,
                    ),
                    g_key,
                    key_col,
                );
                paint_crisp_galley(
                    ui.painter(),
                    Pos2::new(
                        row_rect.right() - g_val.size().x,
                        row_rect.center().y - g_val.mesh_bounds.center().y,
                    ),
                    g_val,
                    val_col,
                );
            }
        });
    });

    clicked_window
}

fn paint_plan_badge(
    ui: &mut egui::Ui,
    plan: &str,
    brand_rgb: [u8; 3],
    skin: &DesktopSkinPalette,
    s: f32,
) {
    let brand_col = Color32::from_rgb(brand_rgb[0], brand_rgb[1], brand_rgb[2]);
    let bg_raw = mix_tint(
        skin.surface,
        brand_col,
        if skin.is_dark { 0.22 } else { 0.13 },
    );
    let bg = Color32::from_rgb(bg_raw.r(), bg_raw.g(), bg_raw.b());
    let fg = if skin.is_dark {
        ensure_contrast_over(mix_tint(brand_col, Color32::WHITE, 0.26), bg, 4.5)
    } else {
        ensure_contrast_over(brand_col, bg, 4.5)
    };
    let pad_x = 6.0 * s;
    let max_text_w = (ui.available_width() - pad_x * 2.0).clamp(16.0 * s, 60.0 * s);
    let g = fit_label_to_px(
        ui,
        plan,
        tfont(Surface::Panel, TypeRole::Caption, s),
        max_text_w,
        fg,
    );
    let h = 17.0 * s;
    let sz = Vec2::new(g.size().x + pad_x * 2.0, h);
    let (rect, _) = ui.allocate_exact_size(sz, Sense::hover());
    ui.painter().rect_filled(rect, h * 0.5, bg);
    paint_crisp_galley(
        ui.painter(),
        rect.center() - g.mesh_bounds.center().to_vec2(),
        g,
        fg,
    );
}
