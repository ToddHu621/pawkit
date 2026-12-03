//! 百宝袋「AI 额度」页（轻量 20pt 账号条 + 统一 86pt 双栏仪表与本机 Token 明细）。

mod bento;
mod model;
mod provider_logo;
mod rings;
mod strip;
#[cfg(test)]
mod tests;

use super::assistant_tabs::{fit_single_line_galley, mix_tint, paint_dashed_rounded_rect};
use super::*;
use crate::ui::settings_view::SettingsSection;
use crate::ui::theme::{tfont, tfont_w, Surface, TypeRole};
use rings::{paint_ai_empty_gauge_art, quota_compact_chip, quota_primary_pill};

#[allow(unused_imports)]
pub(crate) use model::{
    format_primary_window_title, format_reset_schedule, format_strip_status_text,
    resolve_active_primary_window, select_primary_window,
};
#[allow(unused_imports)]
pub(crate) use provider_logo::{
    paint_pixel_snapped_logo, paint_pixel_snapped_logo_alpha, paint_pixel_snapped_logo_tinted,
    provider_logo_mask_texture, provider_logo_texture, provider_logo_texture_tinted,
    quota_semantic_color,
};
#[allow(dead_code, unused_imports)]
pub(crate) use rings::paint_concentric_quota_rings;

impl PawPanelState {
    pub(super) fn render_tab_ai_quota(
        &mut self,
        ui: &mut egui::Ui,
        body: &PawPanelBodyData<'_>,
        close_now: &mut bool,
        out: &mut PawFrameOutput,
    ) {
        let s = active_drawer_scale(ui.ctx());
        let skin = active_desktop_skin(ui.ctx());
        let cfg = &body.settings.ai_quota;

        if !super::ai_quota_is_active(body.settings) {
            self.render_ai_quota_empty_card(
                ui,
                &skin,
                s,
                "AI 额度监控已关闭",
                "开启后实时同步 Codex、Claude、API 与中转站余量",
                None,
                ("开启 AI 额度", true),
                close_now,
                out,
            );
            return;
        }

        let enabled_accounts = cfg.enabled_accounts();
        if enabled_accounts.is_empty() {
            self.render_ai_quota_empty_card(
                ui,
                &skin,
                s,
                "还没有连接 AI 账号",
                "免配置识别 Codex / Claude / Kimi，或接入 API 与中转站",
                Some("识别本机"),
                ("添加账号", false),
                close_now,
                out,
            );
            return;
        }

        let selected_idx = enabled_accounts
            .iter()
            .position(|a| a.id == cfg.selected_account_id)
            .unwrap_or(0);
        let active_acc = enabled_accounts[selected_idx];
        let quota_state = self.ai_quota_snapshot.clone();
        let refreshing = quota_state.as_ref().is_some_and(|q| q.refreshing);
        let status = quota_state
            .as_ref()
            .and_then(|q| q.statuses.get(&active_acc.id));

        let recent_hint = self
            .ai_refresh_feedback_until
            .is_some_and(|until| Instant::now() < until);
        if recent_hint {
            out.animating = true;
        } else {
            self.ai_refresh_feedback_until = None;
        }

        // 严格控制本页垂直总高度：顶栏 20pt + 间距 4pt + 主体 86pt = 110pt (<= 114pt 预算)
        ui.spacing_mut().item_spacing.y = 0.0;

        // 1. 顶部 20pt 精简工具条：左侧账号页签（单账号轻量品牌标 / 多账号下划线页签）+ 右侧时间与刷新钮
        self.render_ai_account_strip(
            ui,
            &skin,
            s,
            &enabled_accounts,
            selected_idx,
            status,
            refreshing,
            recent_hint,
            body.settings.paw_reduce_motion,
            out,
        );
        ui.add_space(4.0 * s);

        // 2. 统一 86pt 仪表主体：左环 + 中央核心窗口元信息 + 可见细竖线 + 右侧明细列
        self.render_ai_account_bento(
            ui,
            &skin,
            s,
            body.now.timestamp(),
            active_acc,
            cfg.display_mode,
            status,
            close_now,
            out,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn render_ai_quota_empty_card(
        &mut self,
        ui: &mut egui::Ui,
        skin: &DesktopSkinPalette,
        s: f32,
        title: &str,
        subtitle: &str,
        discover_btn: Option<&str>,
        settings_btn: (&str, bool),
        close_now: &mut bool,
        out: &mut PawFrameOutput,
    ) {
        ui.spacing_mut().item_spacing.y = 0.0;
        let avail_w = ui.available_width().max(200.0 * s);
        let card_h = 108.0 * s;
        let (card_rect, _) = ui.allocate_exact_size(Vec2::new(avail_w, card_h), Sense::hover());

        paint_dashed_rounded_rect(
            ui.painter(),
            card_rect.shrink(1.0 * s),
            11.5 * s,
            1.05 * s,
            mix_tint(skin.stage_border, skin.text_muted, 0.36),
            5.5 * s,
            4.0 * s,
            0.0,
        );

        let inner = card_rect.shrink2(Vec2::new(14.0 * s, 10.0 * s));
        let art_rect = Rect::from_center_size(
            Pos2::new(inner.left() + 22.0 * s, inner.center().y),
            Vec2::splat(42.0 * s),
        );
        paint_ai_empty_gauge_art(ui.painter(), art_rect, skin, s);

        let block_h = 68.0 * s;
        let right_left = (art_rect.right() + 12.0 * s).min(inner.right());
        let right_rect = Rect::from_min_size(
            Pos2::new(right_left, inner.center().y - block_h * 0.5),
            Vec2::new((inner.right() - right_left).max(40.0 * s), block_h),
        );
        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(right_rect), |ui| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 3.0 * s;
                quota_text_line(
                    ui,
                    title,
                    tfont_w(Surface::Panel, TypeRole::Headline, Weight::Bold, s),
                    skin.text_primary,
                );
                quota_text_line(
                    ui,
                    subtitle,
                    tfont(Surface::Panel, TypeRole::Footnote, s),
                    skin.text_secondary,
                );
                ui.add_space(4.5 * s);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.5 * s;
                    if let Some(disc_lbl) = discover_btn {
                        if quota_primary_pill(ui, disc_lbl, s).clicked() {
                            out.commands.push(StageCommand::DiscoverAiQuotaAccounts);
                        }
                    }
                    let open_settings = if settings_btn.1 {
                        quota_primary_pill(ui, settings_btn.0, s).clicked()
                    } else {
                        quota_compact_chip(ui, settings_btn.0, false, s).clicked()
                    };
                    if open_settings {
                        out.commands
                            .push(StageCommand::OpenSettingsSection(SettingsSection::AiQuota));
                        *close_now = true;
                    }
                });
            });
        });
    }
}

fn quota_text_line(ui: &mut egui::Ui, text: &str, font: FontId, color: Color32) {
    let g = fit_single_line_galley(
        ui.painter(),
        text,
        font,
        color,
        ui.available_width().max(24.0),
    );
    let (rect, _) = ui.allocate_exact_size(g.size(), Sense::hover());
    paint_crisp_galley(ui.painter(), rect.min, g, color);
}

fn fit_label_to_px(
    ui: &egui::Ui,
    label: &str,
    font: FontId,
    max_text_w: f32,
    color: Color32,
) -> std::sync::Arc<egui::Galley> {
    let full = ui
        .painter()
        .layout_no_wrap(label.to_string(), font.clone(), color);
    if full.size().x <= max_text_w {
        return full;
    }
    let chars: Vec<char> = label.chars().collect();
    for take_n in (1..chars.len()).rev() {
        let candidate = format!("{}…", chars[..take_n].iter().collect::<String>());
        let g = ui.painter().layout_no_wrap(candidate, font.clone(), color);
        if g.size().x <= max_text_w || take_n == 1 {
            return g;
        }
    }
    full
}
