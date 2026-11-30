//! 百宝袋「AI → 会话」子页（18pt 实时统计条 + 4pt 间距 + 88pt 滚动会话列表，严格 <= 112pt 统一高度预算）。

use super::assistant_tabs::{fit_single_line_galley, paint_dashed_rounded_rect, paint_sparkle_4pt};
use super::*;
use crate::assist::ai_sessions::{format_relative_age, AgentSession, SessionPhase};
use crate::ui::settings_view::SettingsSection;
use crate::ui::theme::{linear_premul, tfont, tfont_w, Surface, TypeRole};

const JUMP_FEEDBACK_TTL: Duration = Duration::from_secs(10);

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
) -> (&'static str, Color32, Color32, Color32) {
    if session.is_stale_running {
        let badge_bg = mix_rgb(row_bg, skin.text_muted, if skin.is_dark { 0.22 } else { 0.14 });
        let badge_fg = ensure_contrast_over(skin.text_secondary, badge_bg, 4.5);
        return ("上次运行", skin.text_muted, badge_bg, badge_fg);
    }
    match session.phase {
        SessionPhase::Blocked => {
            let badge_bg = mix_rgb(row_bg, skin.coral, if skin.is_dark { 0.26 } else { 0.15 });
            let badge_fg = ensure_contrast_over(skin.coral, badge_bg, 4.5);
            let dot = ensure_contrast_over(skin.coral, row_bg, 3.0);
            ("等待操作", dot, badge_bg, badge_fg)
        }
        SessionPhase::Running => {
            let badge_bg = mix_rgb(row_bg, skin.sage, if skin.is_dark { 0.24 } else { 0.14 });
            let badge_fg = ensure_contrast_over(skin.sage, badge_bg, 4.5);
            let dot = ensure_contrast_over(skin.sage, row_bg, 3.0);
            ("进行中", dot, badge_bg, badge_fg)
        }
        SessionPhase::Completed => {
            let badge_bg = mix_rgb(row_bg, skin.sage, if skin.is_dark { 0.14 } else { 0.09 });
            let badge_fg = ensure_contrast_over(
                mix_rgb(skin.text_secondary, skin.sage, 0.52),
                badge_bg,
                4.5,
            );
            let dot = mix_rgb(skin.text_muted, skin.sage, 0.55);
            ("已完成", dot, badge_bg, badge_fg)
        }
        SessionPhase::Aborted => {
            let badge_bg = mix_rgb(row_bg, skin.text_muted, if skin.is_dark { 0.20 } else { 0.12 });
            let badge_fg = ensure_contrast_over(skin.text_secondary, badge_bg, 4.5);
            ("已中断", skin.text_muted, badge_bg, badge_fg)
        }
        SessionPhase::Uncertain => {
            let badge_bg = mix_rgb(row_bg, skin.text_muted, if skin.is_dark { 0.20 } else { 0.12 });
            let badge_fg = ensure_contrast_over(skin.text_secondary, badge_bg, 4.5);
            ("待确认", skin.text_muted, badge_bg, badge_fg)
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
        let s = active_drawer_scale(ui.ctx());
        let skin = active_desktop_skin(ui.ctx());
        let active = super::ai_sessions_is_active(body.settings);

        ui.spacing_mut().item_spacing.y = 0.0;

        if !active {
            self.render_ai_sessions_empty_card(
                ui,
                &skin,
                s,
                "AI 会话追踪尚未开启",
                "开启后自动追踪本机 Codex / Claude Code 多会话进度与完成提醒",
                ("去开启", EmptyAction::OpenSettings),
                None,
                close_now,
                out,
            );
            return;
        }

        let snap = self.ai_sessions_snapshot.clone();
        let Some(snap) = snap.filter(|sn| sn.codex_root_present || sn.claude_root_present) else {
            self.render_ai_sessions_empty_card(
                ui,
                &skin,
                s,
                "未检测到本机 AI 会话目录",
                "启动 Codex 或 Claude Code 后将自动追踪活跃任务与完成提醒",
                ("刷新", EmptyAction::Refresh),
                Some(("去设置", EmptyAction::OpenSettings)),
                close_now,
                out,
            );
            return;
        };

        if snap.sessions.is_empty() {
            if snap.unknown_origin_count > 0 {
                let sub = format!(
                    "已略过 {} 个非桌面来源，可在设置中开启显示",
                    snap.unknown_origin_count
                );
                self.render_ai_sessions_empty_card(
                    ui,
                    &skin,
                    s,
                    "暂未识别到桌面端会话",
                    &sub,
                    ("刷新", EmptyAction::Refresh),
                    Some(("去设置", EmptyAction::OpenSettings)),
                    close_now,
                    out,
                );
            } else {
                self.render_ai_sessions_empty_card(
                    ui,
                    &skin,
                    s,
                    "暂无活跃 AI 会话",
                    "在 Codex 或 Claude Code 发起任务后，这里会实时同步进度并支持一键回到现场",
                    ("刷新", EmptyAction::Refresh),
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

        // 1. 顶部 18pt 实时摘要条（左侧统计 + 右侧无框刷新）
        let surface_rgb = opaque_rgb(skin.surface);
        split_row(
            ui,
            18.0 * s,
            |ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                let mut parts: Vec<(String, Color32)> = Vec::with_capacity(3);
                if snap.blocked_count > 0 {
                    parts.push((
                        format!("待操作 {}", snap.blocked_count),
                        ensure_contrast_over(skin.coral, surface_rgb, 4.5),
                    ));
                }
                if snap.active_count > 0 {
                    parts.push((
                        format!("进行中 {}", snap.active_count),
                        ensure_contrast_over(skin.sage, surface_rgb, 4.5),
                    ));
                }
                if snap.completed_recent_count > 0 {
                    parts.push((
                        format!("最近完成 {}", snap.completed_recent_count),
                        ensure_contrast_over(skin.text_secondary, surface_rgb, 4.5),
                    ));
                }
                if parts.is_empty() {
                    parts.push((
                        format!("共 {} 个会话", snap.sessions.len()),
                        ensure_contrast_over(skin.text_secondary, surface_rgb, 4.5),
                    ));
                }

                let mut job = LayoutJob::default();
                job.wrap.max_width = ui.available_width().max(24.0);
                job.wrap.max_rows = 1;
                job.wrap.break_anywhere = true;
                let font = tfont(Surface::Panel, TypeRole::Caption, s);
                let sep_col = skin.text_muted;
                for (idx, (text, col)) in parts.into_iter().enumerate() {
                    if idx > 0 {
                        job.append(" · ", 0.0, TextFormat::simple(font.clone(), sep_col));
                    }
                    job.append(&text, 0.0, TextFormat::simple(font.clone(), col));
                }
                let galley = ui.painter().layout_job(job);
                let (rect, _) =
                    ui.allocate_exact_size(Vec2::new(galley.size().x, 18.0 * s), Sense::hover());
                paint_crisp_galley(
                    ui.painter(),
                    Pos2::new(rect.left(), rect.center().y - galley.mesh_bounds.center().y),
                    galley,
                    skin.text_secondary,
                );
            },
            |ui| {
                if sessions_borderless_action(ui, "刷新", &skin, s).clicked() {
                    out.commands.push(StageCommand::RefreshAiSessions);
                }
            },
        );

        // 2. 4pt 间距
        ui.add_space(4.0 * s);

        // 3. 88pt 严格限高滚动会话列表（18 + 4 + 88 = 110pt <= 112pt 预算）
        let list_h = 88.0 * s;
        let avail_w = ui.available_width().max(180.0 * s);
        let now_ts = body.now.timestamp();
        ui.allocate_ui_with_layout(
            Vec2::new(avail_w, list_h),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                ui.set_min_width(avail_w);
                ui.set_max_width(avail_w);
                ui.set_max_height(list_h);
                ui.spacing_mut().scroll.bar_width = 3.0 * s;

                let scroll_out = egui::ScrollArea::vertical()
                    .id_salt("paw_ai_sessions_scroll")
                    .max_width(avail_w)
                    .max_height(list_h)
                    .min_scrolled_height(list_h)
                    .auto_shrink([false, false])
                    .scroll_bar_visibility(
                        egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded,
                    )
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 3.0 * s;
                        let row_w = (avail_w - 4.0 * s).max(160.0 * s);
                        for (idx, session) in snap.sessions.iter().enumerate() {
                            let jump_err = active_feedback.as_ref().and_then(|(tid, msg)| {
                                (tid == &session.key.thread_id).then_some(msg.as_str())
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
                    });

                if ui.rect_contains_pointer(scroll_out.inner_rect) {
                    super::mark_panel_wheel_owned(ui.ctx());
                }
            },
        );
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
                .push(StageCommand::OpenSettingsSection(SettingsSection::AiQuota));
            *close_now = true;
        }
        EmptyAction::Refresh => {
            out.commands.push(StageCommand::RefreshAiSessions);
        }
    }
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
    let (badge_label, dot_col, badge_bg, badge_fg) = phase_visual_style(session, row_bg, skin);

    // 1. 右侧「回到会话」按钮（可跳转时渲染）
    if session.can_jump {
        let btn_lbl = "回到会话";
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
        if paint_inline_row_button(ui, btn_rect, btn_id, btn_lbl, solid_accent, skin, s).clicked() {
            out.commands.push(StageCommand::OpenAiSession {
                provider: session.key.provider.id_str().to_owned(),
                thread_id: session.key.thread_id.clone(),
            });
        }
        right_cursor = btn_rect.left() - 4.0 * s;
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
        let mapped_provider = match session.key.provider {
            crate::assist::ai_sessions::AgentProvider::Codex => {
                Some(crate::assist::AiProvider::Codex)
            }
            crate::assist::ai_sessions::AgentProvider::ClaudeCode => {
                Some(crate::assist::AiProvider::Claude)
            }
            crate::assist::ai_sessions::AgentProvider::CursorAgent => {
                Some(crate::assist::AiProvider::CursorGrok)
            }
            crate::assist::ai_sessions::AgentProvider::Custom => None,
        };
        let logo_drawn = mapped_provider.is_some_and(|prov| {
            super::ai_quota_tab::paint_pixel_snapped_logo_tinted(
                ui.painter(),
                ui.ctx(),
                logo_center,
                logo_sz,
                prov,
                skin.text_secondary,
                1.0,
            )
        });
        if !logo_drawn {
            paint_sparkle_4pt(ui.painter(), logo_center, 4.0 * s, dot_col);
        }
    }

    let text_left = logo_center.x + logo_sz * 0.5 + 4.5 * s;
    let text_avail = (right_cursor - text_left).max(24.0 * s);
    let title_str = if !session.title.trim().is_empty() {
        session.title.trim()
    } else if !session.project_name.trim().is_empty() {
        session.project_name.trim()
    } else {
        session.key.provider.label()
    };

    let age = format_relative_age(session.updated_at_ts, now_ts);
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

        let copy_g = ui.painter().layout_no_wrap(
            "复制 ID".to_owned(),
            tfont(Surface::Panel, TypeRole::Caption, s),
            skin.text_primary,
        );
        let copy_w = copy_g.size().x + 9.0 * s;
        let copy_rect = Rect::from_min_size(
            Pos2::new(err_right - copy_w, err_cy - chip_h * 0.5),
            Vec2::new(copy_w, chip_h),
        );
        let copy_id = ui.id().with(("ai_sess_copy_id", idx, session.key.thread_id.as_str()));
        if paint_inline_row_button(ui, copy_rect, copy_id, "复制 ID", None, skin, s).clicked() {
            out.commands
                .push(StageCommand::CopyAiSessionId(session.key.thread_id.clone()));
        }
        err_right = copy_rect.left() - 4.0 * s;

        let retry_g = ui.painter().layout_no_wrap(
            "重试".to_owned(),
            tfont(Surface::Panel, TypeRole::Caption, s),
            skin.text_primary,
        );
        let retry_w = retry_g.size().x + 9.0 * s;
        let retry_rect = Rect::from_min_size(
            Pos2::new(err_right - retry_w, err_cy - chip_h * 0.5),
            Vec2::new(retry_w, chip_h),
        );
        let retry_id = ui.id().with(("ai_sess_retry", idx, session.key.thread_id.as_str()));
        if paint_inline_row_button(ui, retry_rect, retry_id, "重试", None, skin, s).clicked() {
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
            last_scan_ts: Some(ts),
            last_error: None,
            generation: 1,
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
            last_scan_ts: Some(ts),
            last_error: None,
            generation: 2,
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
}
