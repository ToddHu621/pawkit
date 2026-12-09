//! 百宝袋「AI → 会话」子页（18pt 实时统计条 + 4pt 间距 + 88pt 滚动会话列表，严格 <= 112pt 统一高度预算）。

use super::assistant_tabs::{fit_single_line_galley, paint_dashed_rounded_rect, paint_sparkle_4pt};
use super::*;
use crate::assist::ai_sessions::{
    format_relative_age, AgentProvider, AgentSession, SessionPhase, COMPLETED_RECENT_SECS,
};
use crate::ui::i18n::{active_locale, l_loc, AppLocale};
use crate::ui::settings_view::SettingsSection;
use crate::ui::theme::{linear_premul, tfont, tfont_w, Surface, TypeRole};

const JUMP_FEEDBACK_TTL: Duration = Duration::from_secs(10);

fn provider_sort_rank(provider: AgentProvider) -> u8 {
    match provider {
        AgentProvider::Codex => 0,
        AgentProvider::ClaudeCode => 1,
        AgentProvider::Antigravity => 2,
        AgentProvider::WorkBuddy => 3,
        AgentProvider::CursorAgent => 4,
        AgentProvider::Kiro => 5,
        AgentProvider::OpenCode => 6,
        AgentProvider::GeminiCli => 7,
        AgentProvider::Cline => 8,
        AgentProvider::Windsurf => 9,
        AgentProvider::Trae => 10,
        AgentProvider::KimiCli => 11,
        AgentProvider::QwenCode => 12,
        AgentProvider::Custom => 13,
    }
}

fn provider_short_label(provider: AgentProvider, loc: AppLocale) -> &'static str {
    match provider {
        AgentProvider::Codex => "Codex",
        AgentProvider::ClaudeCode => "Claude",
        AgentProvider::Antigravity => "Antigravity",
        AgentProvider::WorkBuddy => "WorkBuddy",
        AgentProvider::CursorAgent => "Cursor",
        AgentProvider::Kiro => "Kiro",
        AgentProvider::OpenCode => "OpenCode",
        AgentProvider::GeminiCli => "Gemini",
        AgentProvider::Cline => "Cline",
        AgentProvider::Windsurf => "Windsurf",
        AgentProvider::Trae => "Trae",
        AgentProvider::KimiCli => "Kimi",
        AgentProvider::QwenCode => "Qwen",
        AgentProvider::Custom => l_loc(loc, "自定义", "Custom"),
    }
}

fn provider_display_label(provider: AgentProvider, loc: AppLocale) -> &'static str {
    if provider == AgentProvider::Custom {
        l_loc(loc, "自定义", "Custom")
    } else {
        provider.label()
    }
}

fn format_relative_age_loc(updated_ts: i64, now_ts: i64, loc: AppLocale) -> String {
    if !loc.is_english() {
        return format_relative_age(updated_ts, now_ts);
    }
    let diff = now_ts.saturating_sub(updated_ts);
    if diff < 60 {
        "Now".into()
    } else if diff < 3600 {
        format!("{}m ago", diff / 60)
    } else if diff < 86_400 {
        format!("{}h ago", diff / 3600)
    } else if diff < 2 * 86_400 {
        "Yesterday".into()
    } else {
        format!("{}d ago", diff / 86_400)
    }
}

struct ProviderSessionGroup<'a> {
    provider: AgentProvider,
    sessions: Vec<&'a AgentSession>,
    best_phase: SessionPhase,
    has_live_non_stale: bool,
    blocked_count: usize,
    running_count: usize,
    completed_recent_count: usize,
    latest_ts: i64,
}

fn build_provider_groups<'a>(
    sessions: &'a [AgentSession],
    ref_ts: i64,
) -> Vec<ProviderSessionGroup<'a>> {
    let mut groups: Vec<ProviderSessionGroup<'a>> = Vec::new();
    for session in sessions {
        let prov = session.key.provider;
        if let Some(existing) = groups.iter_mut().find(|g| g.provider == prov) {
            existing.sessions.push(session);
        } else {
            groups.push(ProviderSessionGroup {
                provider: prov,
                sessions: vec![session],
                best_phase: session.phase,
                has_live_non_stale: false,
                blocked_count: 0,
                running_count: 0,
                completed_recent_count: 0,
                latest_ts: session.updated_at_ts,
            });
        }
    }

    for group in &mut groups {
        group.sessions.sort_by(|a, b| {
            a.phase
                .cmp(&b.phase)
                .then_with(|| b.updated_at_ts.cmp(&a.updated_at_ts))
                .then_with(|| a.key.thread_id.cmp(&b.key.thread_id))
        });
        group.best_phase = group
            .sessions
            .iter()
            .map(|s| s.phase)
            .min()
            .unwrap_or(SessionPhase::Uncertain);
        group.has_live_non_stale = group.sessions.iter().any(|s| {
            !s.is_stale_running && matches!(s.phase, SessionPhase::Blocked | SessionPhase::Running)
        });
        group.blocked_count = group
            .sessions
            .iter()
            .filter(|s| s.phase == SessionPhase::Blocked)
            .count();
        group.running_count = group
            .sessions
            .iter()
            .filter(|s| s.phase == SessionPhase::Running && !s.is_stale_running)
            .count();
        group.completed_recent_count = group
            .sessions
            .iter()
            .filter(|s| {
                s.phase == SessionPhase::Completed
                    && ref_ts.saturating_sub(s.updated_at_ts) <= COMPLETED_RECENT_SECS
            })
            .count();
        group.latest_ts = group
            .sessions
            .iter()
            .map(|s| s.updated_at_ts)
            .max()
            .unwrap_or(0);
    }

    groups.sort_by(|a, b| {
        a.best_phase
            .cmp(&b.best_phase)
            .then_with(|| b.has_live_non_stale.cmp(&a.has_live_non_stale))
            .then_with(|| b.latest_ts.cmp(&a.latest_ts))
            .then_with(|| provider_sort_rank(a.provider).cmp(&provider_sort_rank(b.provider)))
    });
    groups
}

fn filter_pill_palette(
    selected: bool,
    hovered: bool,
    pressed: bool,
    skin: &DesktopSkinPalette,
) -> (Color32, Color32, Color32) {
    if selected {
        let base = mix_rgb(
            opaque_rgb(skin.selected_pill),
            skin.caramel,
            if skin.is_dark { 0.18_f32 } else { 0.10_f32 },
        );
        let fill = if pressed {
            mix_rgb(base, skin.text_primary, 0.12_f32)
        } else if hovered {
            mix_rgb(base, skin.text_primary, 0.06_f32)
        } else {
            base
        };
        let bd = mix_rgb(fill, skin.caramel, if skin.is_dark { 0.52_f32 } else { 0.42_f32 });
        (opaque_rgb(fill), opaque_rgb(bd), skin.text_primary)
    } else {
        let base = opaque_rgb(skin.neutral_chip);
        let fill = if pressed {
            mix_rgb(
                opaque_rgb(skin.neutral_chip_hover),
                skin.text_primary,
                0.08_f32,
            )
        } else if hovered {
            opaque_rgb(skin.neutral_chip_hover)
        } else {
            base
        };
        let bd = mix_rgb(fill, opaque_over(fill, skin.stage_border), 0.88_f32);
        let txt = if hovered || pressed {
            skin.text_primary
        } else {
            skin.text_secondary
        };
        (opaque_rgb(fill), opaque_rgb(bd), txt)
    }
}

#[inline]
fn opaque_rgb(col: Color32) -> Color32 {
    Color32::from_rgb(col.r(), col.g(), col.b())
}

#[inline]
fn opaque_over(base: Color32, col: Color32) -> Color32 {
    let base_rgb = opaque_rgb(base);
    if col.a() == 255 {
        col
    } else if col.a() == 0 {
        base_rgb
    } else {
        mix_rgb(base_rgb, opaque_rgb(col), f32::from(col.a()) / 255.0)
    }
}

fn paint_sessions_empty_art(
    painter: &egui::Painter,
    rect: Rect,
    skin: &DesktopSkinPalette,
    s: f32,
) {
    let c = rect.center();
    let card_w = (rect.width() * 0.72).max(24.0 * s);
    let card_h = (rect.height() * 0.56).max(18.0 * s);
    let back = Rect::from_center_size(c + Vec2::new(-2.4 * s, -2.0 * s), Vec2::new(card_w, card_h));
    let front = Rect::from_center_size(c + Vec2::new(2.0 * s, 2.2 * s), Vec2::new(card_w, card_h));
    let border_col = opaque_over(skin.surface, skin.stage_border);
    let stroke_w = (1.0 * s).max(1.0);

    painter.rect_filled(back, 5.0 * s, opaque_rgb(skin.neutral_chip));
    painter.rect_filled(front, 5.0 * s, opaque_rgb(skin.selected_pill));
    painter.rect_stroke(
        front,
        5.0 * s,
        Stroke::new(stroke_w, border_col),
        StrokeKind::Inside,
    );

    let dot_col = ensure_contrast_over(skin.sage, opaque_rgb(skin.selected_pill), 3.0);
    painter.circle_filled(
        Pos2::new(front.left() + 6.0 * s, front.center().y - 3.2 * s),
        2.3 * s,
        dot_col,
    );
    let bar_hi = mix_rgb(opaque_rgb(skin.selected_pill), skin.text_secondary, 0.55);
    let bar_lo = mix_rgb(opaque_rgb(skin.selected_pill), skin.text_muted, 0.42);
    painter.rect_filled(
        Rect::from_min_size(
            Pos2::new(front.left() + 10.5 * s, front.center().y - 4.2 * s),
            Vec2::new((card_w - 15.0 * s).max(8.0 * s), 2.0 * s),
        ),
        1.0 * s,
        bar_hi,
    );
    painter.rect_filled(
        Rect::from_min_size(
            Pos2::new(front.left() + 5.0 * s, front.center().y + 2.2 * s),
            Vec2::new((card_w - 12.0 * s).max(8.0 * s), 1.8 * s),
        ),
        0.9 * s,
        bar_lo,
    );
    paint_sparkle_4pt(
        painter,
        Pos2::new(front.right() + 2.2 * s, front.top() - 2.0 * s),
        3.2 * s,
        skin.text_secondary,
    );
}

#[allow(clippy::too_many_arguments)]
fn sessions_primary_pill(
    ui: &mut egui::Ui,
    id_salt: impl std::hash::Hash,
    label: &str,
    accent: Color32,
    height: f32,
    pad_x: f32,
    skin: &DesktopSkinPalette,
    s: f32,
) -> egui::Response {
    let (fill_base, fg) = skin.primary_action_colors(accent);
    let g = ui.painter().layout_no_wrap(
        label.to_owned(),
        tfont_w(Surface::Panel, TypeRole::Caption, Weight::Medium, s),
        fg,
    );
    let w = (g.size().x + pad_x * 2.0).max(height);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, height), Sense::click());
    let _ = id_salt;
    resp.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), label)
    });
    if ui.is_rect_visible(rect) {
        let pressed = resp.is_pointer_button_down_on();
        let draw_r = if pressed { rect.shrink(0.45 * s) } else { rect };
        let bg = if pressed {
            mix_rgb(fill_base, fg, 0.16)
        } else if resp.hovered() {
            mix_rgb(fill_base, fg, 0.09)
        } else {
            fill_base
        };
        let fg_checked = ensure_contrast_over(fg, bg, 4.5);
        ui.painter()
            .rect_filled(draw_r, draw_r.height() * 0.5, opaque_rgb(bg));
        paint_crisp_galley(
            ui.painter(),
            draw_r.center() - g.mesh_bounds.center().to_vec2(),
            g,
            fg_checked,
        );
    }
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

fn sessions_subtle_chip(
    ui: &mut egui::Ui,
    label: &str,
    height: f32,
    pad_x: f32,
    skin: &DesktopSkinPalette,
    s: f32,
) -> egui::Response {
    let base_bg = opaque_rgb(skin.neutral_chip);
    let base_fg = ensure_contrast_over(skin.text_secondary, base_bg, 4.5);
    let g = ui.painter().layout_no_wrap(
        label.to_owned(),
        tfont(Surface::Panel, TypeRole::Caption, s),
        base_fg,
    );
    let w = (g.size().x + pad_x * 2.0).max(height);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, height), Sense::click());
    resp.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), label)
    });
    if ui.is_rect_visible(rect) {
        let pressed = resp.is_pointer_button_down_on();
        let draw_r = if pressed { rect.shrink(0.4 * s) } else { rect };
        let bg = if pressed {
            mix_rgb(opaque_rgb(skin.neutral_chip_hover), skin.text_primary, 0.08)
        } else if resp.hovered() {
            opaque_rgb(skin.neutral_chip_hover)
        } else {
            base_bg
        };
        let fg = ensure_contrast_over(
            if resp.hovered() || pressed {
                skin.text_primary
            } else {
                skin.text_secondary
            },
            bg,
            4.5,
        );
        ui.painter().rect_filled(draw_r, draw_r.height() * 0.5, bg);
        let border = mix_rgb(bg, opaque_over(bg, skin.stage_border), 0.9);
        ui.painter().rect_stroke(
            draw_r,
            draw_r.height() * 0.5,
            Stroke::new((1.0 * s).max(1.0), border),
            StrokeKind::Inside,
        );
        paint_crisp_galley(
            ui.painter(),
            draw_r.center() - g.mesh_bounds.center().to_vec2(),
            g,
            fg,
        );
    }
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

fn sessions_borderless_action(
    ui: &mut egui::Ui,
    label: &str,
    skin: &DesktopSkinPalette,
    s: f32,
) -> egui::Response {
    let base_fg = ensure_contrast_over(skin.text_secondary, opaque_rgb(skin.surface), 4.5);
    let g = ui.painter().layout_no_wrap(
        label.to_owned(),
        tfont(Surface::Panel, TypeRole::Caption, s),
        base_fg,
    );
    let h = 17.5 * s;
    let w = (g.size().x + 10.0 * s).max(26.0 * s);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, h), Sense::click());
    resp.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), label)
    });
    if ui.is_rect_visible(rect) {
        let hovered = resp.hovered() || resp.has_focus();
        let pressed = resp.is_pointer_button_down_on();
        if hovered || pressed {
            let tint = linear_premul(
                skin.text_primary,
                if pressed { 0.14 } else { 0.08 },
            );
            ui.painter().rect_filled(rect, h * 0.5, tint);
        }
        let fg = if hovered || pressed {
            skin.text_primary
        } else {
            base_fg
        };
        paint_crisp_galley(
            ui.painter(),
            rect.center() - g.mesh_bounds.center().to_vec2(),
            g,
            fg,
        );
    }
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

fn phase_visual_style(
    session: &AgentSession,
    row_bg: Color32,
    skin: &DesktopSkinPalette,
    loc: AppLocale,
) -> (&'static str, Color32, Color32, Color32) {
    if session.is_stale_running {
        let badge_bg = mix_rgb(row_bg, skin.text_muted, if skin.is_dark { 0.22 } else { 0.14 });
        let badge_fg = ensure_contrast_over(skin.text_secondary, badge_bg, 4.5);
        return (l_loc(loc, "上次运行", "Last run"), skin.text_muted, badge_bg, badge_fg);
    }
    match session.phase {
        SessionPhase::Blocked => {
            let badge_bg = mix_rgb(row_bg, skin.coral, if skin.is_dark { 0.26 } else { 0.15 });
            let badge_fg = ensure_contrast_over(skin.coral, badge_bg, 4.5);
            let dot = ensure_contrast_over(skin.coral, row_bg, 3.0);
            (l_loc(loc, "等待操作", "Action"), dot, badge_bg, badge_fg)
        }
        SessionPhase::Running => {
            let badge_bg = mix_rgb(row_bg, skin.sage, if skin.is_dark { 0.24 } else { 0.14 });
            let badge_fg = ensure_contrast_over(skin.sage, badge_bg, 4.5);
            let dot = ensure_contrast_over(skin.sage, row_bg, 3.0);
            (l_loc(loc, "进行中", "Running"), dot, badge_bg, badge_fg)
        }
        SessionPhase::Completed => {
            let badge_bg = mix_rgb(row_bg, skin.sage, if skin.is_dark { 0.14 } else { 0.09 });
            let badge_fg = ensure_contrast_over(
                mix_rgb(skin.text_secondary, skin.sage, 0.52),
                badge_bg,
                4.5,
            );
            let dot = mix_rgb(skin.text_muted, skin.sage, 0.55);
            (l_loc(loc, "已完成", "Done"), dot, badge_bg, badge_fg)
        }
        SessionPhase::Aborted => {
            let badge_bg = mix_rgb(row_bg, skin.text_muted, if skin.is_dark { 0.20 } else { 0.12 });
            let badge_fg = ensure_contrast_over(skin.text_secondary, badge_bg, 4.5);
            (l_loc(loc, "已中断", "Stopped"), skin.text_muted, badge_bg, badge_fg)
        }
        SessionPhase::Uncertain => {
            let badge_bg = mix_rgb(row_bg, skin.text_muted, if skin.is_dark { 0.20 } else { 0.12 });
            let badge_fg = ensure_contrast_over(skin.text_secondary, badge_bg, 4.5);
            (l_loc(loc, "待确认", "Pending"), skin.text_muted, badge_bg, badge_fg)
        }
    }
}

fn paint_inline_row_button(
    ui: &mut egui::Ui,
    rect: Rect,
    id: Id,
    label: &str,
    solid_accent: Option<Color32>,
    skin: &DesktopSkinPalette,
    s: f32,
) -> egui::Response {
    let resp = ui
        .interact(rect, id, Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    resp.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), label)
    });
    if ui.is_rect_visible(rect) {
        let pressed = resp.is_pointer_button_down_on();
        let draw_r = if pressed { rect.shrink(0.35 * s) } else { rect };
        let rad = draw_r.height() * 0.5;
        let (bg, fg, draw_border) = if let Some(accent) = solid_accent {
            let (base_fill, on_fill) = skin.primary_action_colors(accent);
            let fill = if pressed {
                mix_rgb(base_fill, on_fill, 0.16)
            } else if resp.hovered() {
                mix_rgb(base_fill, on_fill, 0.09)
            } else {
                base_fill
            };
            let fg_checked = ensure_contrast_over(on_fill, fill, 4.5);
            (opaque_rgb(fill), fg_checked, false)
        } else {
            let base = opaque_rgb(skin.selected_pill);
            let fill = if pressed {
                mix_rgb(base, skin.text_primary, 0.12)
            } else if resp.hovered() {
                mix_rgb(base, skin.text_primary, 0.06)
            } else {
                base
            };
            let fg_checked = ensure_contrast_over(skin.text_primary, fill, 4.5);
            (fill, fg_checked, true)
        };
        ui.painter().rect_filled(draw_r, rad, bg);
        if draw_border {
            let bd = mix_rgb(bg, opaque_over(bg, skin.stage_border), 0.9);
            ui.painter().rect_stroke(
                draw_r,
                rad,
                Stroke::new((1.0 * s).max(1.0), bd),
                StrokeKind::Inside,
            );
        }
        let g = ui.painter().layout_no_wrap(
            label.to_owned(),
            tfont_w(
                Surface::Panel,
                TypeRole::Caption,
                if solid_accent.is_some() {
                    Weight::Medium
                } else {
                    Weight::Regular
                },
                s,
            ),
            fg,
        );
        paint_crisp_galley(
            ui.painter(),
            draw_r.center() - g.mesh_bounds.center().to_vec2(),
            g,
            fg,
        );
    }
    resp
}

impl PawPanelState {
    pub(super) fn render_tab_ai_sessions(
        &mut self,
        ui: &mut egui::Ui,
        body: &PawPanelBodyData<'_>,
        close_now: &mut bool,
        out: &mut PawFrameOutput,
    ) {
        let loc = active_locale(ui.ctx());
        let s = active_drawer_scale(ui.ctx());
        let skin = active_desktop_skin(ui.ctx());
        let active = super::ai_sessions_is_active(body.settings);

        ui.spacing_mut().item_spacing.y = 0.0;

        if !active {
            self.render_ai_sessions_empty_card(
                ui,
                &skin,
                s,
                l_loc(loc, "AI 会话追踪尚未开启", "AI session tracking off"),
                l_loc(
                    loc,
                    "开启后自动追踪本机 Codex / Antigravity / Claude Code / WorkBuddy / Kiro / Cursor 等会话进度与完成提醒",
                    "Track local Codex, Antigravity, Claude Code, Cursor & more",
                ),
                (l_loc(loc, "去开启", "Enable"), EmptyAction::OpenSettings),
                None,
                close_now,
                out,
            );
            return;
        }

        let snap = self.ai_sessions_snapshot.clone();
        let Some(snap) = snap.filter(|sn| sn.has_any_root() || !sn.sessions.is_empty()) else {
            self.render_ai_sessions_empty_card(
                ui,
                &skin,
                s,
                l_loc(loc, "未检测到本机 AI 会话目录", "No local AI sessions found"),
                l_loc(
                    loc,
                    "启动 Codex / Antigravity / Claude Code / WorkBuddy / Kiro / Cursor 等工具后将自动追踪活跃任务",
                    "Start Codex, Antigravity, Claude Code, or Cursor to track",
                ),
                (l_loc(loc, "刷新", "Refresh"), EmptyAction::Refresh),
                Some((l_loc(loc, "去设置", "Settings"), EmptyAction::OpenSettings)),
                close_now,
                out,
            );
            return;
        };

        if snap.sessions.is_empty() {
            if snap.unknown_origin_count > 0 {
                let sub = if loc.is_english() {
                    format!(
                        "Skipped {} non-desktop items (toggle in Settings)",
                        snap.unknown_origin_count
                    )
                } else {
                    format!(
                        "已略过 {} 个非桌面来源，可在设置中开启显示",
                        snap.unknown_origin_count
                    )
                };
                self.render_ai_sessions_empty_card(
                    ui,
                    &skin,
                    s,
                    l_loc(loc, "暂未识别到桌面端会话", "No desktop sessions yet"),
                    &sub,
                    (l_loc(loc, "刷新", "Refresh"), EmptyAction::Refresh),
                    Some((l_loc(loc, "去设置", "Settings"), EmptyAction::OpenSettings)),
                    close_now,
                    out,
                );
            } else {
                self.render_ai_sessions_empty_card(
                    ui,
                    &skin,
                    s,
                    l_loc(loc, "暂无活跃 AI 会话", "No active AI sessions"),
                    l_loc(
                        loc,
                        "在 Codex / Antigravity / Claude Code / WorkBuddy / Kiro / Cursor 等发起任务后，这里会实时同步并支持一键回到现场",
                        "Start a task in Codex, Antigravity, Claude Code, or Cursor",
                    ),
                    (l_loc(loc, "刷新", "Refresh"), EmptyAction::Refresh),
                    None,
                    close_now,
                    out,
                );
            }
            return;
        }

        // 清理过期跳转报错，未过期时安排精确单次重绘（0% 空转 CPU）
        let active_feedback = match &self.ai_session_jump_feedback {
            Some((tid, msg, at)) => {
                let elapsed = at.elapsed();
                if elapsed >= JUMP_FEEDBACK_TTL {
                    self.ai_session_jump_feedback = None;
                    None
                } else {
                    ui.ctx()
                        .request_repaint_after(JUMP_FEEDBACK_TTL.saturating_sub(elapsed));
                    Some((tid.clone(), msg.clone()))
                }
            }
            None => None,
        };

        let now_ts = body.now.timestamp();
        let ref_ts = snap.last_scan_ts.map_or(now_ts, |scan| scan.max(now_ts));
        let groups = build_provider_groups(&snap.sessions, ref_ts);

        // 自动自愈过滤态：若当前筛选的平台已无任何活跃/近期会话，自动回退至「全部」并同步确认状态
        if let Some(filter_prov) = self.ai_session_provider_filter {
            if !groups.iter().any(|g| g.provider == filter_prov) {
                self.ai_session_provider_filter = None;
                self.acknowledge_completed_ai_sessions();
            }
        }
        let mut effective_filter = self.ai_session_provider_filter;

        // 1. 顶部 18pt 实时摘要/分平台筛选条（左侧单平台品牌摘要或多平台筛选胶囊 + 右侧无框刷新）
        let surface_rgb = opaque_rgb(skin.surface);
        let mut next_filter_action: Option<Option<AgentProvider>> = None;
        split_row(
            ui,
            18.0 * s,
            |ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                if groups.len() == 1 {
                    let grp = &groups[0];
                    let avail_left = ui.available_width().max(32.0 * s);
                    let emblem_sz = 11.0 * s;
                    let emblem_gap = 4.5 * s;

                    let mut parts: Vec<(String, Color32)> = Vec::with_capacity(3);
                    if grp.blocked_count > 0 {
                        parts.push((
                            format!("{} {}", l_loc(loc, "待操作", "Action"), grp.blocked_count),
                            ensure_contrast_over(skin.coral, surface_rgb, 4.5),
                        ));
                    }
                    if grp.running_count > 0 {
                        parts.push((
                            format!("{} {}", l_loc(loc, "进行中", "Running"), grp.running_count),
                            ensure_contrast_over(skin.sage, surface_rgb, 4.5),
                        ));
                    }
                    if grp.completed_recent_count > 0 {
                        parts.push((
                            format!(
                                "{} {}",
                                l_loc(loc, "最近完成", "Done"),
                                grp.completed_recent_count
                            ),
                            ensure_contrast_over(skin.text_secondary, surface_rgb, 4.5),
                        ));
                    }
                    if parts.is_empty() {
                        parts.push((
                            if loc.is_english() {
                                format!("{} sessions", grp.sessions.len())
                            } else {
                                format!("共 {} 个会话", grp.sessions.len())
                            },
                            ensure_contrast_over(skin.text_secondary, surface_rgb, 4.5),
                        ));
                    }

                    let mut job = LayoutJob::default();
                    job.wrap.max_width = (avail_left - emblem_sz - emblem_gap).max(24.0);
                    job.wrap.max_rows = 1;
                    job.wrap.break_anywhere = true;
                    let brand_font =
                        tfont_w(Surface::Panel, TypeRole::Caption, Weight::Medium, s);
                    let brand_col = ensure_contrast_over(skin.text_primary, surface_rgb, 4.5);
                    let font = tfont(Surface::Panel, TypeRole::Caption, s);
                    let sep_col = ensure_contrast_over(skin.text_muted, surface_rgb, 3.2);

                    job.append(
                        provider_display_label(grp.provider, loc),
                        0.0,
                        TextFormat::simple(brand_font, brand_col),
                    );
                    for (text, col) in parts {
                        job.append(" · ", 0.0, TextFormat::simple(font.clone(), sep_col));
                        job.append(&text, 0.0, TextFormat::simple(font.clone(), col));
                    }
                    let galley = ui.painter().layout_job(job);
                    let total_w = (emblem_sz + emblem_gap + galley.size().x).min(avail_left);
                    let (rect, _) =
                        ui.allocate_exact_size(Vec2::new(total_w, 18.0 * s), Sense::hover());
                    if ui.is_rect_visible(rect) {
                        let cy = rect.center().y;
                        let emblem_c = Pos2::new(rect.left() + emblem_sz * 0.5, cy);
                        super::top::paint_agent_provider_emblem(
                            ui.painter(),
                            emblem_c,
                            emblem_sz,
                            grp.provider,
                            brand_col,
                            &skin,
                            1.0_f32,
                            s,
                        );
                        paint_crisp_galley(
                            ui.painter(),
                            Pos2::new(
                                rect.left() + emblem_sz + emblem_gap,
                                cy - galley.mesh_bounds.center().y,
                            ),
                            galley,
                            brand_col,
                        );
                    }
                } else {
                    let avail_left = ui.available_width().max(48.0 * s);
                    let pill_h = 17.5 * s;
                    let pill_r = 8.75 * s;
                    let pill_gap = 4.0 * s;
                    let pad_x = 5.0 * s;
                    let emblem_sz = 10.2 * s;
                    let dot_d = 4.0 * s;
                    let stroke_w = (1.0 * s).max(1.0);

                    let all_sel = effective_filter.is_none();
                    let all_lbl = format!("{} {}", l_loc(loc, "全部", "All"), snap.sessions.len());
                    let g_all_probe = ui.painter().layout_no_wrap(
                        all_lbl.clone(),
                        tfont_w(
                            Surface::Panel,
                            TypeRole::Caption,
                            if all_sel {
                                Weight::Medium
                            } else {
                                Weight::Regular
                            },
                            s,
                        ),
                        skin.text_primary,
                    );
                    let all_w = (g_all_probe.size().x + 10.0 * s).max(pill_h);

                    struct PillSpec {
                        provider: AgentProvider,
                        selected: bool,
                        short_name: &'static str,
                        count_txt: String,
                        dot_raw: Option<Color32>,
                        tier1_w: f32,
                        tier2_w: f32,
                    }

                    let mut specs = Vec::with_capacity(groups.len());
                    for grp in &groups {
                        let sel = effective_filter == Some(grp.provider);
                        let f = tfont_w(
                            Surface::Panel,
                            TypeRole::Caption,
                            if sel {
                                Weight::Medium
                            } else {
                                Weight::Regular
                            },
                            s,
                        );
                        let short_name = provider_short_label(grp.provider, loc);
                        let count_txt = grp.sessions.len().to_string();
                        let gn = ui
                            .painter()
                            .layout_no_wrap(short_name.to_owned(), f.clone(), skin.text_primary);
                        let gc = ui
                            .painter()
                            .layout_no_wrap(count_txt.clone(), f, skin.text_primary);
                        let dot_raw = if grp.blocked_count > 0 {
                            Some(skin.coral)
                        } else if grp.running_count > 0 {
                            Some(skin.sage)
                        } else {
                            None
                        };
                        let dot_w = if dot_raw.is_some() {
                            2.4 * s + dot_d
                        } else {
                            0.0_f32
                        };
                        let tier1_w = pad_x * 2.0
                            + emblem_sz
                            + 2.8 * s
                            + gn.size().x
                            + dot_w
                            + 2.4 * s
                            + gc.size().x;
                        let tier2_w = pad_x * 2.0 + emblem_sz + dot_w + 2.4 * s + gc.size().x;
                        specs.push(PillSpec {
                            provider: grp.provider,
                            selected: sel,
                            short_name,
                            count_txt,
                            dot_raw,
                            tier1_w,
                            tier2_w,
                        });
                    }

                    let tier1_total = all_w
                        + (specs.len() as f32) * pill_gap
                        + specs.iter().map(|sp| sp.tier1_w).sum::<f32>();
                    let show_names = groups.len() < 4 && tier1_total <= avail_left + 0.5_f32
                        || tier1_total <= avail_left + 0.5_f32;

                    // Pill 0: 全部 {total}
                    let (all_rect, all_resp) =
                        ui.allocate_exact_size(Vec2::new(all_w, pill_h), Sense::click());
                    let all_resp = all_resp.on_hover_cursor(CursorIcon::PointingHand);
                    all_resp.widget_info(|| {
                        egui::WidgetInfo::selected(
                            egui::WidgetType::SelectableLabel,
                            ui.is_enabled(),
                            all_sel,
                            &all_lbl,
                        )
                    });
                    if ui.is_rect_visible(all_rect) {
                        let pressed = all_resp.is_pointer_button_down_on();
                        let draw_r = if pressed {
                            all_rect.shrink(0.35 * s)
                        } else {
                            all_rect
                        };
                        let (bg, bd, fg_raw) = filter_pill_palette(
                            all_sel,
                            all_resp.hovered(),
                            pressed,
                            &skin,
                        );
                        let fg = ensure_contrast_over(fg_raw, bg, 4.5);
                        ui.painter().rect_filled(draw_r, pill_r, bg);
                        ui.painter().rect_stroke(
                            draw_r,
                            pill_r,
                            Stroke::new(stroke_w, bd),
                            StrokeKind::Inside,
                        );
                        let g_all = ui.painter().layout_no_wrap(
                            all_lbl.clone(),
                            tfont_w(
                                Surface::Panel,
                                TypeRole::Caption,
                                if all_sel {
                                    Weight::Medium
                                } else {
                                    Weight::Regular
                                },
                                s,
                            ),
                            fg,
                        );
                        paint_crisp_galley(
                            ui.painter(),
                            draw_r.center() - g_all.mesh_bounds.center().to_vec2(),
                            g_all,
                            fg,
                        );
                    }
                    if all_resp.clicked() {
                        next_filter_action = Some(None);
                    }

                    let mut used_w = all_w;
                    for sp in specs {
                        let pw = if show_names { sp.tier1_w } else { sp.tier2_w };
                        if used_w + pill_gap + pw > avail_left + 0.5_f32 && !sp.selected {
                            continue;
                        }
                        ui.add_space(pill_gap);
                        used_w += pill_gap + pw;

                        let (prect, presp) =
                            ui.allocate_exact_size(Vec2::new(pw, pill_h), Sense::click());
                        let presp = presp.on_hover_cursor(CursorIcon::PointingHand);
                        let a11y_lbl = format!(
                            "{} {}",
                            provider_display_label(sp.provider, loc),
                            sp.count_txt
                        );
                        presp.widget_info(|| {
                            egui::WidgetInfo::selected(
                                egui::WidgetType::SelectableLabel,
                                ui.is_enabled(),
                                sp.selected,
                                &a11y_lbl,
                            )
                        });
                        if ui.is_rect_visible(prect) {
                            let pressed = presp.is_pointer_button_down_on();
                            let draw_r = if pressed {
                                prect.shrink(0.35 * s)
                            } else {
                                prect
                            };
                            let (bg, bd, fg_raw) = filter_pill_palette(
                                sp.selected,
                                presp.hovered(),
                                pressed,
                                &skin,
                            );
                            let fg = ensure_contrast_over(fg_raw, bg, 4.5);
                            let cnt_fg = if sp.selected {
                                fg
                            } else {
                                ensure_contrast_over(skin.text_muted, bg, 3.8)
                            };
                            ui.painter().rect_filled(draw_r, pill_r, bg);
                            ui.painter().rect_stroke(
                                draw_r,
                                pill_r,
                                Stroke::new(stroke_w, bd),
                                StrokeKind::Inside,
                            );

                            let cy = draw_r.center().y;
                            let mut cx = prect.left() + pad_x;
                            let emblem_c = Pos2::new(cx + emblem_sz * 0.5, cy);
                            super::top::paint_agent_provider_emblem(
                                ui.painter(),
                                emblem_c,
                                emblem_sz,
                                sp.provider,
                                fg,
                                &skin,
                                1.0_f32,
                                s,
                            );
                            cx += emblem_sz;

                            let font = tfont_w(
                                Surface::Panel,
                                TypeRole::Caption,
                                if sp.selected {
                                    Weight::Medium
                                } else {
                                    Weight::Regular
                                },
                                s,
                            );
                            if show_names {
                                cx += 2.8 * s;
                                let gn = ui.painter().layout_no_wrap(
                                    sp.short_name.to_owned(),
                                    font.clone(),
                                    fg,
                                );
                                let gn_w = gn.size().x;
                                paint_crisp_galley(
                                    ui.painter(),
                                    Pos2::new(cx, cy - gn.mesh_bounds.center().y),
                                    gn,
                                    fg,
                                );
                                cx += gn_w;
                            }
                            if let Some(raw_dot) = sp.dot_raw {
                                cx += 2.4 * s;
                                let dot_col = opaque_rgb(ensure_contrast_over(raw_dot, bg, 3.0));
                                ui.painter().circle_filled(
                                    Pos2::new(cx + dot_d * 0.5, cy),
                                    dot_d * 0.5,
                                    dot_col,
                                );
                                cx += dot_d;
                            }
                            cx += 2.4 * s;
                            let gc = ui
                                .painter()
                                .layout_no_wrap(sp.count_txt.clone(), font, cnt_fg);
                            paint_crisp_galley(
                                ui.painter(),
                                Pos2::new(cx, cy - gc.mesh_bounds.center().y),
                                gc,
                                cnt_fg,
                            );
                        }
                        if presp.clicked() {
                            let target = if sp.selected {
                                None
                            } else {
                                Some(sp.provider)
                            };
                            next_filter_action = Some(target);
                        }
                    }
                }
            },
            |ui| {
                if sessions_borderless_action(ui, l_loc(loc, "刷新", "Refresh"), &skin, s).clicked()
                {
                    out.commands.push(StageCommand::RefreshAiSessions);
                }
            },
        );

        if let Some(target_filter) = next_filter_action {
            self.ai_session_provider_filter = target_filter;
            self.acknowledge_completed_ai_sessions();
            effective_filter = self.ai_session_provider_filter;
            ui.ctx().request_repaint();
        }

        // 2. 4pt 间距
        ui.add_space(4.0 * s);

        // 3. 88pt 严格限高滚动会话列表（18 + 4 + 88 = 110pt <= 112pt 预算）
        let list_h = 88.0 * s;
        let avail_w = ui.available_width().max(180.0 * s);
        let mut clicked_section_provider: Option<AgentProvider> = None;
        ui.allocate_ui_with_layout(
            Vec2::new(avail_w, list_h),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                ui.set_min_width(avail_w);
                ui.set_max_width(avail_w);
                ui.set_max_height(list_h);
                ui.spacing_mut().scroll.bar_width = 3.0 * s;

                let scroll_salt = (
                    "paw_ai_sessions_scroll",
                    effective_filter.map(|p| p.id_str()).unwrap_or("all"),
                );
                let scroll_out = egui::ScrollArea::vertical()
                    .id_salt(scroll_salt)
                    .max_width(avail_w)
                    .max_height(list_h)
                    .min_scrolled_height(list_h)
                    .auto_shrink([false, false])
                    .scroll_bar_visibility(
                        egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded,
                    )
                    .show(ui, |ui| {
                        let row_w = (avail_w - 4.0 * s).max(160.0 * s);
                        if effective_filter.is_none() && groups.len() >= 2 {
                            // 「全部」多平台分组视图：
                            // 13.5pt 分组标题 + 2pt + 26pt 首行 + 4pt 组距 + 13.5pt + 2pt + 26pt = 87pt <= 88pt，
                            // 确保首帧同时完整呈现前两个 AI 平台的标题与各自首条会话。
                            ui.spacing_mut().item_spacing.y = 0.0;
                            let mut flat_idx = 0usize;
                            for (g_idx, grp) in groups.iter().enumerate() {
                                if g_idx > 0 {
                                    ui.add_space(4.0 * s);
                                }
                                if render_provider_section_header(ui, grp, row_w, &skin, s)
                                    .clicked()
                                {
                                    clicked_section_provider = Some(grp.provider);
                                }
                                ui.add_space(2.0 * s);
                                for (s_idx, session) in grp.sessions.iter().enumerate() {
                                    if s_idx > 0 {
                                        ui.add_space(2.5 * s);
                                    }
                                    let jump_err =
                                        active_feedback.as_ref().and_then(|(tid, msg)| {
                                            (tid == &session.key.thread_id)
                                                .then_some(msg.as_str())
                                        });
                                    render_session_row(
                                        ui,
                                        flat_idx,
                                        session,
                                        jump_err,
                                        now_ts,
                                        row_w,
                                        &skin,
                                        s,
                                        out,
                                    );
                                    flat_idx += 1;
                                }
                            }
                        } else {
                            ui.spacing_mut().item_spacing.y = 3.0 * s;
                            let target_grp = match effective_filter {
                                Some(prov) => groups.iter().find(|g| g.provider == prov),
                                None => groups.first(),
                            };
                            if let Some(grp) = target_grp {
                                for (idx, session) in grp.sessions.iter().enumerate() {
                                    let jump_err =
                                        active_feedback.as_ref().and_then(|(tid, msg)| {
                                            (tid == &session.key.thread_id)
                                                .then_some(msg.as_str())
                                        });
                                    render_session_row(
                                        ui,
                                        idx,
                                        session,
                                        jump_err,
                                        now_ts,
                                        row_w,
                                        &skin,
                                        s,
                                        out,
                                    );
                                }
                            }
                        }
                    });

                if scroll_out.content_size.y > scroll_out.inner_rect.height() + 1.0
                    && ui.rect_contains_pointer(scroll_out.inner_rect)
                {
                    super::mark_panel_wheel_owned(ui.ctx());
                }
            },
        );

        if let Some(prov) = clicked_section_provider {
            self.ai_session_provider_filter = Some(prov);
            self.acknowledge_completed_ai_sessions();
            ui.ctx().request_repaint();
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_ai_sessions_empty_card(
        &mut self,
        ui: &mut egui::Ui,
        skin: &DesktopSkinPalette,
        s: f32,
        title: &str,
        subtitle: &str,
        primary_btn: (&str, EmptyAction),
        secondary_btn: Option<(&str, EmptyAction)>,
        close_now: &mut bool,
        out: &mut PawFrameOutput,
    ) {
        let avail_w = ui.available_width().max(200.0 * s);
        let card_h = 108.0 * s;
        let (card_rect, _) = ui.allocate_exact_size(Vec2::new(avail_w, card_h), Sense::hover());

        let dash_col = mix_rgb(
            opaque_over(skin.surface, skin.stage_border),
            skin.text_muted,
            0.36,
        );
        paint_dashed_rounded_rect(
            ui.painter(),
            card_rect.shrink(1.0 * s),
            11.5 * s,
            (1.05 * s).max(1.0),
            dash_col,
            5.5 * s,
            4.0 * s,
            0.0,
        );

        let inner = card_rect.shrink2(Vec2::new(14.0 * s, 10.0 * s));
        let art_rect = Rect::from_center_size(
            Pos2::new(inner.left() + 22.0 * s, inner.center().y),
            Vec2::splat(42.0 * s),
        );
        paint_sessions_empty_art(ui.painter(), art_rect, skin, s);

        let block_h = 68.0 * s;
        let right_left = (art_rect.right() + 12.0 * s).min(inner.right());
        let right_rect = Rect::from_min_size(
            Pos2::new(right_left, inner.center().y - block_h * 0.5),
            Vec2::new((inner.right() - right_left).max(40.0 * s), block_h),
        );
        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(right_rect), |ui| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 3.0 * s;
                let max_w = ui.available_width().max(24.0);
                let g_title = fit_single_line_galley(
                    ui.painter(),
                    title,
                    tfont_w(Surface::Panel, TypeRole::Headline, Weight::Bold, s),
                    skin.text_primary,
                    max_w,
                );
                let (tr, _) = ui.allocate_exact_size(g_title.size(), Sense::hover());
                paint_crisp_galley(ui.painter(), tr.min, g_title, skin.text_primary);

                let g_sub = fit_single_line_galley(
                    ui.painter(),
                    subtitle,
                    tfont(Surface::Panel, TypeRole::Footnote, s),
                    skin.text_secondary,
                    max_w,
                );
                let (sr, _) = ui.allocate_exact_size(g_sub.size(), Sense::hover());
                paint_crisp_galley(ui.painter(), sr.min, g_sub, skin.text_secondary);

                ui.add_space(4.5 * s);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.5 * s;
                    let btn_h = (23.0 * s).clamp(21.5, 28.0);
                    if sessions_primary_pill(
                        ui,
                        ("ai_sess_empty_pri", primary_btn.0),
                        primary_btn.0,
                        skin.caramel,
                        btn_h,
                        9.0 * s,
                        skin,
                        s,
                    )
                    .clicked()
                    {
                        dispatch_empty_action(primary_btn.1, close_now, out);
                    }
                    if let Some((sec_lbl, sec_act)) = secondary_btn {
                        if sessions_subtle_chip(ui, sec_lbl, btn_h, 8.0 * s, skin, s).clicked() {
                            dispatch_empty_action(sec_act, close_now, out);
                        }
                    }
                });
            });
        });
    }
}

#[derive(Clone, Copy)]
enum EmptyAction {
    OpenSettings,
    Refresh,
}

fn dispatch_empty_action(action: EmptyAction, close_now: &mut bool, out: &mut PawFrameOutput) {
    match action {
        EmptyAction::OpenSettings => {
            out.commands
                .push(StageCommand::OpenSettingsSection(SettingsSection::AiSessions));
            *close_now = true;
        }
        EmptyAction::Refresh => {
            out.commands.push(StageCommand::RefreshAiSessions);
        }
    }
}

fn render_provider_section_header(
    ui: &mut egui::Ui,
    grp: &ProviderSessionGroup<'_>,
    row_w: f32,
    skin: &DesktopSkinPalette,
    s: f32,
) -> egui::Response {
    let loc = active_locale(ui.ctx());
    let hdr_h = 13.5 * s;
    let (hdr_rect, resp) = ui.allocate_exact_size(Vec2::new(row_w, hdr_h), Sense::click());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    let provider_lbl = provider_display_label(grp.provider, loc);
    resp.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::WidgetType::Button,
            ui.is_enabled(),
            provider_lbl,
        )
    });
    if ui.is_rect_visible(hdr_rect) {
        let surface_rgb = opaque_rgb(skin.surface);
        let bg_for_contrast = if resp.hovered() || resp.is_pointer_button_down_on() {
            let hover_bg = opaque_rgb(skin.neutral_chip);
            ui.painter().rect_filled(hdr_rect, 4.0 * s, hover_bg);
            hover_bg
        } else {
            surface_rgb
        };
        let cy = hdr_rect.center().y;
        let emblem_sz = 10.5 * s;
        let emblem_c = Pos2::new(hdr_rect.left() + 2.0 * s + emblem_sz * 0.5, cy);
        let brand_fg = ensure_contrast_over(skin.text_primary, bg_for_contrast, 4.5);
        super::top::paint_agent_provider_emblem(
            ui.painter(),
            emblem_c,
            emblem_sz,
            grp.provider,
            brand_fg,
            skin,
            1.0_f32,
            s,
        );

        let name_x = emblem_c.x + emblem_sz * 0.5 + 4.0 * s;
        let g_name = ui.painter().layout_no_wrap(
            provider_lbl.to_owned(),
            tfont_w(Surface::Panel, TypeRole::Caption, Weight::Medium, s),
            brand_fg,
        );
        let name_w = g_name.size().x;
        paint_crisp_galley(
            ui.painter(),
            Pos2::new(name_x, cy - g_name.mesh_bounds.center().y),
            g_name,
            brand_fg,
        );

        let (status_txt, status_col) = if grp.blocked_count > 0 {
            (
                format!(" · {} {}", l_loc(loc, "待操作", "Action"), grp.blocked_count),
                ensure_contrast_over(skin.coral, bg_for_contrast, 4.5),
            )
        } else if grp.running_count > 0 {
            (
                format!(" · {} {}", l_loc(loc, "进行中", "Running"), grp.running_count),
                ensure_contrast_over(skin.sage, bg_for_contrast, 4.5),
            )
        } else {
            (
                format!(" · {}", grp.sessions.len()),
                ensure_contrast_over(skin.text_muted, bg_for_contrast, 3.6),
            )
        };
        let status_x = name_x + name_w;
        let g_status = ui.painter().layout_no_wrap(
            status_txt,
            tfont(Surface::Panel, TypeRole::Caption, s),
            status_col,
        );
        let status_w = g_status.size().x;
        paint_crisp_galley(
            ui.painter(),
            Pos2::new(status_x, cy - g_status.mesh_bounds.center().y),
            g_status,
            status_col,
        );

        let div_left = status_x + status_w + 6.0 * s;
        let div_right = hdr_rect.right() - 2.0 * s;
        if div_right > div_left + 8.0 * s {
            let div_col = opaque_rgb(mix_rgb(
                surface_rgb,
                opaque_over(surface_rgb, skin.stage_border),
                0.72_f32,
            ));
            ui.painter().line_segment(
                [Pos2::new(div_left, cy), Pos2::new(div_right, cy)],
                Stroke::new((1.0 * s).max(1.0), div_col),
            );
        }
    }
    resp
}

#[allow(clippy::too_many_arguments)]
fn render_session_row(
    ui: &mut egui::Ui,
    idx: usize,
    session: &AgentSession,
    jump_err: Option<&str>,
    now_ts: i64,
    row_w: f32,
    skin: &DesktopSkinPalette,
    s: f32,
    out: &mut PawFrameOutput,
) {
    let loc = active_locale(ui.ctx());
    let row_h = if jump_err.is_some() { 44.0 * s } else { 26.0 * s };
    let (row_rect, _) = ui.allocate_exact_size(Vec2::new(row_w, row_h), Sense::hover());

    let surface_rgb = opaque_rgb(skin.surface);
    let row_bg = if session.phase == SessionPhase::Blocked {
        mix_rgb(surface_rgb, skin.coral, if skin.is_dark { 0.16 } else { 0.08 })
    } else {
        opaque_rgb(skin.neutral_chip)
    };
    let border_col = if session.phase == SessionPhase::Blocked {
        mix_rgb(row_bg, skin.coral, 0.42)
    } else {
        mix_rgb(surface_rgb, opaque_over(surface_rgb, skin.stage_border), 0.85)
    };
    let rad = 7.0 * s;
    let stroke_w = (1.0 * s).max(1.0);
    if ui.is_rect_visible(row_rect) {
        ui.painter().rect_filled(row_rect, rad, row_bg);
        ui.painter().rect_stroke(
            row_rect,
            rad,
            Stroke::new(stroke_w, border_col),
            StrokeKind::Inside,
        );
    }

    let line_cy = row_rect.top() + 13.0 * s;
    let mut right_cursor = row_rect.right() - 5.0 * s;
    let (badge_label, dot_col, badge_bg, badge_fg) = phase_visual_style(session, row_bg, skin, loc);

    // 1. 右侧「回到会话」按钮（支持深度链接或智能窗口聚焦时渲染，同时整行主区域支持点击回到对应窗口）
    let can_focus_or_jump = session.can_jump || session.key.provider.supports_window_focus();
    let mut row_click_right = row_rect.right() - 5.0 * s;
    if can_focus_or_jump {
        let btn_lbl = l_loc(loc, "回到会话", "Open");
        let solid_accent = match session.phase {
            SessionPhase::Blocked => Some(skin.coral),
            SessionPhase::Running if !session.is_stale_running => Some(skin.sage),
            _ => None,
        };
        let probe_g = ui.painter().layout_no_wrap(
            btn_lbl.to_owned(),
            tfont_w(
                Surface::Panel,
                TypeRole::Caption,
                if solid_accent.is_some() {
                    Weight::Medium
                } else {
                    Weight::Regular
                },
                s,
            ),
            skin.text_primary,
        );
        let btn_w = probe_g.size().x + 11.0 * s;
        let btn_h = 18.0 * s;
        let btn_rect = Rect::from_min_size(
            Pos2::new(right_cursor - btn_w, line_cy - btn_h * 0.5),
            Vec2::new(btn_w, btn_h),
        );
        let btn_id = ui.id().with((
            "ai_sess_open_btn",
            idx,
            session.key.provider.id_str(),
            session.key.thread_id.as_str(),
        ));
        let btn_resp = paint_inline_row_button(ui, btn_rect, btn_id, btn_lbl, solid_accent, skin, s);
        if btn_resp.clicked() {
            out.commands.push(StageCommand::OpenAiSession {
                provider: session.key.provider.id_str().to_owned(),
                thread_id: session.key.thread_id.clone(),
            });
        }
        row_click_right = btn_rect.left() - 2.0 * s;
        right_cursor = btn_rect.left() - 4.0 * s;
    }

    if can_focus_or_jump && row_click_right > row_rect.left() + 8.0 * s {
        let hit_rect = Rect::from_min_max(
            row_rect.min,
            Pos2::new(row_click_right, row_rect.top() + 26.0 * s),
        );
        let row_id = ui.id().with((
            "ai_sess_row_hit",
            idx,
            session.key.provider.id_str(),
            session.key.thread_id.as_str(),
        ));
        let row_resp = ui
            .interact(hit_rect, row_id, Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        if row_resp.clicked() {
            out.commands.push(StageCommand::OpenAiSession {
                provider: session.key.provider.id_str().to_owned(),
                thread_id: session.key.thread_id.clone(),
            });
        }
    }

    // 2. 右侧状态徽章胶囊
    let badge_g = ui.painter().layout_no_wrap(
        badge_label.to_owned(),
        tfont(Surface::Panel, TypeRole::Caption, s),
        badge_fg,
    );
    let badge_w = badge_g.size().x + 9.0 * s;
    let badge_h = 16.5 * s;
    let badge_rect = Rect::from_min_size(
        Pos2::new(right_cursor - badge_w, line_cy - badge_h * 0.5),
        Vec2::new(badge_w, badge_h),
    );
    if ui.is_rect_visible(badge_rect) {
        ui.painter()
            .rect_filled(badge_rect, badge_h * 0.5, badge_bg);
        paint_crisp_galley(
            ui.painter(),
            badge_rect.center() - badge_g.mesh_bounds.center().to_vec2(),
            badge_g,
            badge_fg,
        );
    }
    right_cursor = badge_rect.left() - 5.0 * s;

    // 3. 左侧阶段圆点 + 品牌小图标 + 单行标题 + 柔和行内元信息
    let dot_r = 2.6 * s;
    let dot_center = Pos2::new(row_rect.left() + 7.5 * s + dot_r, line_cy);
    let logo_sz = 11.2 * s;
    let logo_center = Pos2::new(dot_center.x + dot_r + 4.5 * s + logo_sz * 0.5, line_cy);
    if ui.is_rect_visible(row_rect) {
        ui.painter().circle_filled(dot_center, dot_r, dot_col);
        super::top::paint_agent_provider_emblem(
            ui.painter(),
            logo_center,
            logo_sz,
            session.key.provider,
            skin.text_secondary,
            skin,
            1.0_f32,
            s,
        );
    }

    let text_left = logo_center.x + logo_sz * 0.5 + 4.5 * s;
    let text_avail = (right_cursor - text_left).max(24.0 * s);
    let title_str = if !session.title.trim().is_empty() {
        session.title.trim()
    } else if !session.project_name.trim().is_empty() {
        session.project_name.trim()
    } else {
        provider_display_label(session.key.provider, loc)
    };

    let age = format_relative_age_loc(session.updated_at_ts, now_ts, loc);
    let project = session.project_name.trim();
    let meta_str = if session.phase == SessionPhase::Blocked {
        if let Some(reason) = session
            .blocked_reason
            .as_deref()
            .map(str::trim)
            .filter(|r| !r.is_empty())
        {
            if project.is_empty() {
                format!("{reason} · {age}")
            } else {
                format!("{project} · {reason}")
            }
        } else if !project.is_empty() && project != title_str {
            format!("{project} · {age}")
        } else {
            age
        }
    } else if !project.is_empty() && project != title_str {
        format!("{project} · {age}")
    } else {
        age
    };

    let title_font = tfont_w(Surface::Panel, TypeRole::Footnote, Weight::Medium, s);
    let meta_font = tfont(Surface::Panel, TypeRole::Caption, s);
    let title_col = ensure_contrast_over(skin.text_primary, row_bg, 4.5);
    let meta_col = ensure_contrast_over(skin.text_muted, row_bg, 3.2);

    let show_meta = !meta_str.is_empty() && text_avail >= 92.0 * s;
    let meta_gap = 5.0 * s;
    let (title_max_w, meta_galley) = if show_meta {
        let meta_budget = (text_avail * 0.44).max(34.0 * s);
        let mg = fit_single_line_galley(ui.painter(), &meta_str, meta_font, meta_col, meta_budget);
        let t_w = (text_avail - mg.size().x - meta_gap).max(36.0 * s);
        (t_w, Some(mg))
    } else {
        (text_avail, None)
    };
    let title_g = fit_single_line_galley(ui.painter(), title_str, title_font, title_col, title_max_w);
    let title_drawn_w = title_g.size().x;
    if ui.is_rect_visible(row_rect) {
        paint_crisp_galley(
            ui.painter(),
            Pos2::new(text_left, line_cy - title_g.mesh_bounds.center().y),
            title_g,
            title_col,
        );
        if let Some(mg) = meta_galley {
            let mx = text_left + title_drawn_w + meta_gap;
            if mx + 12.0 * s <= right_cursor {
                paint_crisp_galley(
                    ui.painter(),
                    Pos2::new(mx, line_cy - mg.mesh_bounds.center().y),
                    mg,
                    meta_col,
                );
            }
        }
    }

    // 4. 行内跳转报错恢复区（当对应 thread_id 存在 10s 内报错时）
    if let Some(err_msg) = jump_err {
        let sep_y = row_rect.top() + 25.5 * s;
        let sep_col = mix_rgb(row_bg, opaque_over(row_bg, skin.stage_border), 0.72);
        if ui.is_rect_visible(row_rect) {
            ui.painter().line_segment(
                [
                    Pos2::new(row_rect.left() + 6.0 * s, sep_y),
                    Pos2::new(row_rect.right() - 6.0 * s, sep_y),
                ],
                Stroke::new(stroke_w, sep_col),
            );
        }
        let err_cy = row_rect.top() + 34.8 * s;
        let mut err_right = row_rect.right() - 5.0 * s;
        let chip_h = 15.5 * s;

        let copy_id_lbl = l_loc(loc, "复制 ID", "Copy ID");
        let copy_g = ui.painter().layout_no_wrap(
            copy_id_lbl.to_owned(),
            tfont(Surface::Panel, TypeRole::Caption, s),
            skin.text_primary,
        );
        let copy_w = copy_g.size().x + 9.0 * s;
        let copy_rect = Rect::from_min_size(
            Pos2::new(err_right - copy_w, err_cy - chip_h * 0.5),
            Vec2::new(copy_w, chip_h),
        );
        let copy_id = ui.id().with(("ai_sess_copy_id", idx, session.key.thread_id.as_str()));
        if paint_inline_row_button(ui, copy_rect, copy_id, copy_id_lbl, None, skin, s).clicked() {
            out.commands
                .push(StageCommand::CopyAiSessionId(session.key.thread_id.clone()));
        }
        err_right = copy_rect.left() - 4.0 * s;

        let retry_lbl = l_loc(loc, "重试", "Retry");
        let retry_g = ui.painter().layout_no_wrap(
            retry_lbl.to_owned(),
            tfont(Surface::Panel, TypeRole::Caption, s),
            skin.text_primary,
        );
        let retry_w = retry_g.size().x + 9.0 * s;
        let retry_rect = Rect::from_min_size(
            Pos2::new(err_right - retry_w, err_cy - chip_h * 0.5),
            Vec2::new(retry_w, chip_h),
        );
        let retry_id = ui.id().with(("ai_sess_retry", idx, session.key.thread_id.as_str()));
        if paint_inline_row_button(ui, retry_rect, retry_id, retry_lbl, None, skin, s).clicked() {
            out.commands.push(StageCommand::OpenAiSession {
                provider: session.key.provider.id_str().to_owned(),
                thread_id: session.key.thread_id.clone(),
            });
        }
        err_right = retry_rect.left() - 5.0 * s;

        let err_left = row_rect.left() + 8.0 * s;
        let err_avail = (err_right - err_left).max(24.0 * s);
        let err_col = ensure_contrast_over(skin.coral, row_bg, 4.5);
        let err_g = fit_single_line_galley(
            ui.painter(),
            err_msg,
            tfont(Surface::Panel, TypeRole::Caption, s),
            err_col,
            err_avail,
        );
        if ui.is_rect_visible(row_rect) {
            paint_crisp_galley(
                ui.painter(),
                Pos2::new(err_left, err_cy - err_g.mesh_bounds.center().y),
                err_g,
                err_col,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assist::ai_sessions::{
        AgentProvider, AgentSession, AgentSessionSnapshot, PhaseSource, SessionKey, SessionOrigin,
        SessionPhase,
    };
    use chrono::TimeZone;
    use std::sync::Arc;

    fn make_session(
        thread_id: &str,
        title: &str,
        project: &str,
        phase: SessionPhase,
        blocked_reason: Option<&str>,
        is_stale_running: bool,
        updated_at_ts: i64,
    ) -> AgentSession {
        AgentSession {
            key: SessionKey::new(AgentProvider::Codex, thread_id),
            origin: SessionOrigin::Desktop,
            title: title.to_owned(),
            cwd: Some(format!(r"D:\work\{project}")),
            project_name: project.to_owned(),
            phase,
            phase_source: PhaseSource::Rollout,
            blocked_reason: blocked_reason.map(str::to_owned),
            active_turn_id: None,
            started_at_ts: updated_at_ts - 120,
            updated_at_ts,
            can_jump: true,
            is_stale_running,
        }
    }

    fn collect_texts(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
        match shape {
            egui::Shape::Text(ts) => {
                out.push((
                    ts.galley.text().to_owned(),
                    ts.galley.mesh_bounds.translate(ts.pos.to_vec2()),
                ));
            }
            egui::Shape::Vec(children) => {
                for ch in children {
                    collect_texts(ch, out);
                }
            }
            _ => {}
        }
    }

    #[test]
    fn ai_sessions_body_stays_within_112pt_budget_with_multiple_sessions_and_jump_error() {
        let now = Local
            .with_ymd_and_hms(2026, 11, 28, 19, 15, 0)
            .single()
            .unwrap();
        let ts = now.timestamp();
        let snap = Arc::new(AgentSessionSnapshot {
            enabled: true,
            sessions: vec![
                make_session(
                    "thread-blocked-1",
                    "重构登录鉴权中间件并补充集成测试",
                    "pawkit",
                    SessionPhase::Blocked,
                    Some("等待命令审批"),
                    false,
                    ts - 15,
                ),
                make_session(
                    "thread-running-2",
                    "实现顶部胶囊状态指示器",
                    "pawkit",
                    SessionPhase::Running,
                    None,
                    false,
                    ts - 40,
                ),
                make_session(
                    "thread-done-3",
                    "修复字体回退与对比度校验",
                    "ui-kit",
                    SessionPhase::Completed,
                    None,
                    false,
                    ts - 180,
                ),
                make_session(
                    "thread-aborted-4",
                    "批量迁移旧版配置表",
                    "migrator",
                    SessionPhase::Aborted,
                    None,
                    false,
                    ts - 600,
                ),
                make_session(
                    "thread-stale-5",
                    "排查上次残留构建任务",
                    "builder",
                    SessionPhase::Uncertain,
                    None,
                    true,
                    ts - 3600,
                ),
            ],
            active_count: 1,
            blocked_count: 1,
            completed_recent_count: 1,
            filtered_subagent_count: 0,
            unknown_origin_count: 0,
            codex_root_present: true,
            claude_root_present: false,
            any_root_present: true,
            detected_providers: vec![AgentProvider::Codex],
            last_scan_ts: Some(ts),
            last_error: None,
            generation: 1,
            ..Default::default()
        });

        let mut settings = Settings::default();
        settings.ai_sessions.enabled = true;
        settings.paw_reduce_motion = true;

        let weather = WeatherPairSnapshot::default();
        let clip_svc = SafeClipboardService::start(false, || {});
        let bag = resolve_paw_bag_summary(&settings, now, 0.0, &[], None, &[], None, true, true);

        for (scale, ppp) in [(1.0_f32, 1.0_f32), (1.0_f32, 1.5_f32), (1.5_f32, 1.5_f32)] {
            let ctx = egui::Context::default();
            crate::ui::theme::install_fonts_and_theme(&ctx);
            ctx.set_pixels_per_point(ppp);

            let mut panel = PawPanelState::default();
            panel.set_ai_sessions_snapshot(Some(Arc::clone(&snap)));
            panel.set_ai_session_jump_feedback(
                "thread-blocked-1".to_owned(),
                "未检测到 codex:// 协议处理程序，请确认已安装桌面端".to_owned(),
            );

            let mut daily = DailyState::default();
            let mut body_h = 0.0_f32;
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(
                        Pos2::ZERO,
                        Vec2::new(348.0 * scale, 160.0 * scale),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    set_active_drawer_scale(ctx, scale);
                    set_desktop_skin(
                        ctx,
                        resolve_effective_desktop_skin(ctx, &settings, 19 * 60, false),
                    );
                    egui::CentralPanel::default()
                        .frame(egui::Frame::NONE)
                        .show(ctx, |ui| {
                            let resp = ui.vertical(|ui| {
                                let body = PawPanelBodyData {
                                    now,
                                    settings: &settings,
                                    daily: &mut daily,
                                    pomo: Pomodoro::Idle,
                                    sedentary_secs: 0.0,
                                    weather: &weather,
                                    clip_svc: &clip_svc,
                                    recent_otps: &[],
                                    media: None,
                                    lyrics: None,
                                    calendar: None,
                                    bag: &bag,
                                    unreads_count: 0,
                                };
                                let mut close_now = false;
                                let mut out = PawFrameOutput::default();
                                panel.render_tab_ai_sessions(ui, &body, &mut close_now, &mut out);
                            });
                            body_h = resp.response.rect.height();
                        });
                },
            );

            assert!(
                body_h <= 112.0 * scale + 0.5,
                "AI 会话主体在 scale={scale} ppp={ppp} 下必须 <= {:.1}pt，实际 {body_h:.2}pt",
                112.0 * scale
            );
        }
    }

    #[test]
    fn ai_sessions_buttons_emit_distinct_open_commands_for_concurrent_sessions_a_and_b() {
        let now = Local
            .with_ymd_and_hms(2026, 11, 28, 19, 20, 0)
            .single()
            .unwrap();
        let ts = now.timestamp();
        let snap = Arc::new(AgentSessionSnapshot {
            enabled: true,
            sessions: vec![
                make_session(
                    "thread-session-a",
                    "并发任务 A：修复设置布局",
                    "pawkit",
                    SessionPhase::Blocked,
                    Some("等待确认"),
                    false,
                    ts - 10,
                ),
                make_session(
                    "thread-session-b",
                    "并发任务 B：编写增量测试",
                    "pawkit",
                    SessionPhase::Running,
                    None,
                    false,
                    ts - 20,
                ),
            ],
            active_count: 1,
            blocked_count: 1,
            completed_recent_count: 0,
            filtered_subagent_count: 0,
            unknown_origin_count: 0,
            codex_root_present: true,
            claude_root_present: false,
            any_root_present: true,
            detected_providers: vec![AgentProvider::Codex],
            last_scan_ts: Some(ts),
            last_error: None,
            generation: 2,
            ..Default::default()
        });

        let mut settings = Settings::default();
        settings.ai_sessions.enabled = true;
        settings.paw_reduce_motion = true;

        let ctx = egui::Context::default();
        crate::ui::theme::install_fonts_and_theme(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(360.0, 140.0));
        let weather = WeatherPairSnapshot::default();
        let clip_svc = SafeClipboardService::start(false, || {});
        let bag = resolve_paw_bag_summary(&settings, now, 0.0, &[], None, &[], None, true, true);
        let mut daily = DailyState::default();
        let mut panel = PawPanelState::default();
        panel.set_ai_sessions_snapshot(Some(snap));

        let mut run_frame = |events: Vec<egui::Event>| -> (egui::FullOutput, Vec<StageCommand>) {
            let mut cmds = Vec::new();
            let full = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    set_active_drawer_scale(ctx, 1.0);
                    set_desktop_skin(
                        ctx,
                        resolve_effective_desktop_skin(ctx, &settings, 19 * 60, false),
                    );
                    egui::CentralPanel::default()
                        .frame(egui::Frame::NONE)
                        .show(ctx, |ui| {
                            let body = PawPanelBodyData {
                                now,
                                settings: &settings,
                                daily: &mut daily,
                                pomo: Pomodoro::Idle,
                                sedentary_secs: 0.0,
                                weather: &weather,
                                clip_svc: &clip_svc,
                                recent_otps: &[],
                                media: None,
                                lyrics: None,
                                calendar: None,
                                bag: &bag,
                                unreads_count: 0,
                            };
                            let mut close_now = false;
                            let mut out = PawFrameOutput::default();
                            panel.render_tab_ai_sessions(ui, &body, &mut close_now, &mut out);
                            cmds.extend(out.commands);
                        });
                },
            );
            (full, cmds)
        };

        let (initial, _) = run_frame(vec![]);
        let mut texts = Vec::new();
        for cs in &initial.shapes {
            collect_texts(&cs.shape, &mut texts);
        }
        let mut btn_centers: Vec<Pos2> = texts
            .iter()
            .filter(|(t, _)| t == "回到会话")
            .map(|(_, r)| r.center())
            .collect();
        btn_centers.sort_by(|a, b| a.y.total_cmp(&b.y));
        assert_eq!(
            btn_centers.len(),
            2,
            "并发 A/B 两个会话应各自渲染独立的「回到会话」按钮: {texts:?}"
        );

        let mut click = |pos: Pos2| -> Vec<StageCommand> {
            let mut out = Vec::new();
            for pressed in [true, false] {
                let (_, cmds) = run_frame(vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ]);
                out.extend(cmds);
            }
            out
        };

        let cmds_a = click(btn_centers[0]);
        assert!(
            cmds_a.iter().any(|c| matches!(
                c,
                StageCommand::OpenAiSession { provider, thread_id }
                    if provider == "codex" && thread_id == "thread-session-a"
            )),
            "点击会话 A 按钮应发出 thread-session-a 的 OpenAiSession: {cmds_a:?}"
        );

        let cmds_b = click(btn_centers[1]);
        assert!(
            cmds_b.iter().any(|c| matches!(
                c,
                StageCommand::OpenAiSession { provider, thread_id }
                    if provider == "codex" && thread_id == "thread-session-b"
            )),
            "点击会话 B 按钮应发出 thread-session-b 的 OpenAiSession: {cmds_b:?}"
        );
    }

    #[test]
    fn multi_provider_sessions_render_section_headers_filter_chips_scoped_ack_and_fit_budget() {
        let now = Local
            .with_ymd_and_hms(2026, 11, 28, 19, 30, 0)
            .single()
            .unwrap();
        let ts = now.timestamp();
        let make_provider_session = |provider: AgentProvider,
                                     thread_id: &str,
                                     title: &str,
                                     phase: SessionPhase,
                                     updated_at_ts: i64| AgentSession {
            key: SessionKey::new(provider, thread_id),
            origin: SessionOrigin::Desktop,
            title: title.to_owned(),
            cwd: Some(r"D:\work\pawkit".to_owned()),
            project_name: "pawkit".to_owned(),
            phase,
            phase_source: PhaseSource::Rollout,
            blocked_reason: (phase == SessionPhase::Blocked).then(|| "等待审批".to_owned()),
            active_turn_id: None,
            started_at_ts: updated_at_ts - 90,
            updated_at_ts,
            can_jump: true,
            is_stale_running: false,
        };

        let snap = Arc::new(AgentSessionSnapshot {
            enabled: true,
            sessions: vec![
                make_provider_session(
                    AgentProvider::Codex,
                    "codex-blocked",
                    "Codex 审批任务",
                    SessionPhase::Blocked,
                    ts - 10,
                ),
                make_provider_session(
                    AgentProvider::Codex,
                    "codex-done",
                    "Codex 已完成任务",
                    SessionPhase::Completed,
                    ts - 20,
                ),
                make_provider_session(
                    AgentProvider::Antigravity,
                    "agy-running",
                    "Antigravity 重构任务",
                    SessionPhase::Running,
                    ts - 15,
                ),
                make_provider_session(
                    AgentProvider::Antigravity,
                    "agy-done",
                    "Antigravity 已完成任务",
                    SessionPhase::Completed,
                    ts - 25,
                ),
                make_provider_session(
                    AgentProvider::WorkBuddy,
                    "wb-done",
                    "WorkBuddy 巡检完成",
                    SessionPhase::Completed,
                    ts - 30,
                ),
            ],
            active_count: 1,
            blocked_count: 1,
            completed_recent_count: 3,
            filtered_subagent_count: 0,
            unknown_origin_count: 0,
            codex_root_present: true,
            claude_root_present: false,
            any_root_present: true,
            detected_providers: vec![
                AgentProvider::Codex,
                AgentProvider::Antigravity,
                AgentProvider::WorkBuddy,
            ],
            last_scan_ts: Some(ts),
            last_error: None,
            generation: 3,
            ..Default::default()
        });

        // 1. 验证按平台过滤打开仅确认该平台的已完成会话，保留其他平台未读完成角标
        let mut ack_panel = PawPanelState::default();
        ack_panel.set_ai_sessions_snapshot(Some(Arc::clone(&snap)));
        ack_panel.open_ai_sessions_tab_for(Some(AgentProvider::Codex));
        assert_eq!(
            ack_panel.ai_session_provider_filter,
            Some(AgentProvider::Codex)
        );
        assert!(ack_panel.is_ai_session_completed_acked("codex:codex-done", ts - 20));
        assert!(
            !ack_panel.is_ai_session_completed_acked("antigravity:agy-done", ts - 25),
            "聚焦 Codex 会话页时必须保留 Antigravity 的未读完成提醒"
        );
        ack_panel.close();
        assert_eq!(ack_panel.ai_session_provider_filter, None);

        // 2. 验证多平台分组标题、顶部筛选胶囊点击切换与恢复「全部」，以及多缩放下严格 <= 112pt 预算
        let mut settings = Settings::default();
        settings.ai_sessions.enabled = true;
        settings.paw_reduce_motion = true;

        let weather = WeatherPairSnapshot::default();
        let clip_svc = SafeClipboardService::start(false, || {});
        let bag = resolve_paw_bag_summary(&settings, now, 0.0, &[], None, &[], None, true, true);

        for (scale, ppp) in [(1.0_f32, 1.0_f32), (1.0_f32, 1.5_f32), (1.5_f32, 1.5_f32)] {
            let ctx = egui::Context::default();
            crate::ui::theme::install_fonts_and_theme(&ctx);
            ctx.set_pixels_per_point(ppp);
            let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(360.0 * scale, 160.0 * scale));
            let mut daily = DailyState::default();
            let mut panel = PawPanelState::default();
            panel.set_ai_sessions_snapshot(Some(Arc::clone(&snap)));

            let mut run_frame =
                |panel: &mut PawPanelState, events: Vec<egui::Event>| -> (egui::FullOutput, f32) {
                    let mut body_h = 0.0_f32;
                    let full = ctx.run(
                        egui::RawInput {
                            screen_rect: Some(screen),
                            events,
                            ..Default::default()
                        },
                        |ctx| {
                            set_active_drawer_scale(ctx, scale);
                            set_desktop_skin(
                                ctx,
                                resolve_effective_desktop_skin(ctx, &settings, 19 * 60, false),
                            );
                            egui::CentralPanel::default()
                                .frame(egui::Frame::NONE)
                                .show(ctx, |ui| {
                                    let resp = ui.vertical(|ui| {
                                        let body = PawPanelBodyData {
                                            now,
                                            settings: &settings,
                                            daily: &mut daily,
                                            pomo: Pomodoro::Idle,
                                            sedentary_secs: 0.0,
                                            weather: &weather,
                                            clip_svc: &clip_svc,
                                            recent_otps: &[],
                                            media: None,
                                            lyrics: None,
                                            calendar: None,
                                            bag: &bag,
                                            unreads_count: 0,
                                        };
                                        let mut close_now = false;
                                        let mut out = PawFrameOutput::default();
                                        panel.render_tab_ai_sessions(
                                            ui,
                                            &body,
                                            &mut close_now,
                                            &mut out,
                                        );
                                    });
                                    body_h = resp.response.rect.height();
                                });
                        },
                    );
                    (full, body_h)
                };

            let (initial, body_h) = run_frame(&mut panel, vec![]);
            assert!(
                body_h <= 112.0 * scale + 0.5,
                "多平台 AI 会话主体在 scale={scale} ppp={ppp} 下必须 <= {:.1}pt，实际 {body_h:.2}pt",
                112.0 * scale
            );

            let grab = |full: &egui::FullOutput| -> Vec<(String, Rect)> {
                let mut texts = Vec::new();
                for cs in &full.shapes {
                    collect_texts(&cs.shape, &mut texts);
                }
                texts
            };
            let init_texts = grab(&initial);

            // 顶部筛选条必须包含「全部 5」与各平台筛选胶囊
            assert!(
                init_texts.iter().any(|(t, r)| t == "全部 5" && r.center().y < 20.0 * scale),
                "顶部筛选条应渲染「全部 5」胶囊: {init_texts:?}"
            );
            for chip_name in ["Codex", "Antigravity", "WorkBuddy"] {
                assert!(
                    init_texts
                        .iter()
                        .any(|(t, r)| t == chip_name && r.center().y < 20.0 * scale),
                    "顶部筛选条应渲染 {chip_name} 品牌胶囊: {init_texts:?}"
                );
            }
            // 滚动列表内应渲染独立的分组标题（Codex 与 Antigravity 分组标题同时出现在列表区域）
            assert!(
                init_texts
                    .iter()
                    .any(|(t, r)| t == "Codex" && r.center().y >= 20.0 * scale),
                "列表区应渲染 Codex 分组标题: {init_texts:?}"
            );
            assert!(
                init_texts
                    .iter()
                    .any(|(t, r)| t == "Antigravity" && r.center().y >= 20.0 * scale),
                "列表区应渲染 Antigravity 分组标题: {init_texts:?}"
            );

            let agy_chip_pos = init_texts
                .iter()
                .find(|(t, r)| t == "Antigravity" && r.center().y < 20.0 * scale)
                .map(|(_, r)| r.center())
                .expect("应找到顶部 Antigravity 筛选胶囊");

            let mut click_at = |panel: &mut PawPanelState, pos: Pos2| -> (egui::FullOutput, f32) {
                let mut last = None;
                for pressed in [true, false] {
                    last = Some(run_frame(
                        panel,
                        vec![
                            egui::Event::PointerMoved(pos),
                            egui::Event::PointerButton {
                                pos,
                                button: egui::PointerButton::Primary,
                                pressed,
                                modifiers: egui::Modifiers::NONE,
                            },
                        ],
                    ));
                }
                last.unwrap()
            };

            // 点击 Antigravity 胶囊：仅展示 Antigravity 会话行，隐藏 Codex / WorkBuddy 行
            let (filtered_out, filtered_h) = click_at(&mut panel, agy_chip_pos);
            assert!(filtered_h <= 112.0 * scale + 0.5);
            assert_eq!(
                panel.ai_session_provider_filter,
                Some(AgentProvider::Antigravity)
            );
            let filtered_texts = grab(&filtered_out);
            assert!(
                filtered_texts.iter().any(|(t, _)| t.contains("Antigravity 重构任务")),
                "筛选 Antigravity 后应展示 Antigravity 会话行: {filtered_texts:?}"
            );
            assert!(
                !filtered_texts.iter().any(|(t, _)| t.contains("Codex 审批任务")),
                "筛选 Antigravity 后不得展示 Codex 会话行: {filtered_texts:?}"
            );
            assert!(
                !filtered_texts.iter().any(|(t, _)| t.contains("WorkBuddy 巡检完成")),
                "筛选 Antigravity 后不得展示 WorkBuddy 会话行: {filtered_texts:?}"
            );

            // 再次点击 Antigravity 胶囊：恢复「全部」多平台视图
            let restore_pos = filtered_texts
                .iter()
                .find(|(t, r)| t == "Antigravity" && r.center().y < 20.0 * scale)
                .map(|(_, r)| r.center())
                .expect("筛选态顶部仍应保留 Antigravity 胶囊");
            let (restored_out, restored_h) = click_at(&mut panel, restore_pos);
            assert!(restored_h <= 112.0 * scale + 0.5);
            assert_eq!(panel.ai_session_provider_filter, None);
            let restored_texts = grab(&restored_out);
            assert!(
                restored_texts.iter().any(|(t, _)| t.contains("Codex 审批任务")),
                "恢复「全部」后应重新展示 Codex 会话行: {restored_texts:?}"
            );
            assert!(
                restored_texts
                    .iter()
                    .any(|(t, r)| t == "Antigravity" && r.center().y >= 20.0 * scale),
                "恢复「全部」后应重新展示分组标题: {restored_texts:?}"
            );
        }
    }
}
