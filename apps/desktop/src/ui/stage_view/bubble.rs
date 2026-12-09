use super::drawers::split_row_right_first;
use super::icons::paint_bubble_kind_icon;
use super::{
    safe_clamp_f32, ActiveDrawer, BubbleAction, BubbleKind, SpeechBubble, StageCommand,
    StageRenderer,
};
use crate::config::{DailyState, EdgeDock, Settings};
use crate::pet::behavior::StageEvaluator;
use crate::shell::native_stage::rect_to_px;
use crate::ui::motion::{step_spring_1d, typewriter_companion_job, SpringPreset};
use crate::ui::theme::{
    build_live_liquid_glass_shell_shapes, commit_card_shadow, ensure_contrast_over,
    paint_crisp_galley, reserve_card_shadow, set_active_drawer_scale, tfont, tformat,
    DesktopSkinPalette, Surface, TypeRole,
};
use eframe::egui::{
    self, epaint, Color32, CursorIcon, Id, Order, Pos2, Rect, Sense, Stroke, Vec2,
};

/// 50% 缩放参考物理比例：桌面消息气泡（原 50% 下 `1.24 * 0.50 = 0.62`）与贴边气泡（`1.12 * 0.50 = 0.56`），
/// 令消息提醒在任意桌宠缩放（40%~125%）下保持恒定屏幕物理尺寸。
const BUBBLE_DISPLAY_SCALE: f32 = 0.62;
const DOCKED_BUBBLE_DISPLAY_SCALE: f32 = 0.56;
const REMINDER_STRIP_DISPLAY_SCALE: f32 = 0.59;

#[inline]
fn stage_zoom_factor(stage_scale: f32) -> f32 {
    if cfg!(windows) && stage_scale.is_finite() {
        stage_scale.max(0.25)
    } else {
        1.0
    }
}

#[inline]
fn safe_clamp_centered(val: f32, lo: f32, hi: f32, fallback_mid: f32) -> f32 {
    if lo.is_finite() && hi.is_finite() && lo <= hi {
        if val.is_finite() {
            val.clamp(lo, hi)
        } else if fallback_mid.is_finite() {
            fallback_mid.clamp(lo, hi)
        } else {
            lo
        }
    } else if fallback_mid.is_finite() {
        fallback_mid
    } else {
        0.0
    }
}

pub(super) struct BubbleRenderInput<'a> {
    pub(super) stage: &'a StageEvaluator,
    pub(super) settings: &'a Settings,
    pub(super) daily: &'a DailyState,
    pub(super) skin: &'a DesktopSkinPalette,
    pub(super) docked: Option<EdgeDock>,
    pub(super) stage_w: f32,
    pub(super) stage_h: f32,
    pub(super) cat_win_x: f32,
    pub(super) cam_shift: Vec2,
    pub(super) paw_cat_mask_rect: Rect,
    pub(super) reminder_cat_rect: Rect,
    pub(super) office_scene_active: bool,
    pub(super) edge_carry_active: bool,
    pub(super) area_stage_bounds: Rect,
    pub(super) ui_s: f32,
    pub(super) ppp: f32,
    pub(super) dt_anim: f32,
}

pub(super) struct PetReminderStripInput<'a> {
    pub(super) stage_w: f32,
    pub(super) stage_h: f32,
    pub(super) stage_scale: f32,
    pub(super) ppp: f32,
    pub(super) reminder_cat_rect: Rect,
    pub(super) speech_rect: Option<Rect>,
    pub(super) skin: &'a DesktopSkinPalette,
    pub(super) active_drawer_open: bool,
    pub(super) edge_carry_active: bool,
}

impl StageRenderer {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_speech_bubble(
        &mut self,
        ctx: &egui::Context,
        input: BubbleRenderInput<'_>,
        bubble: &mut Option<SpeechBubble>,
        active_drawer: &mut Option<ActiveDrawer>,
        commands: &mut Vec<StageCommand>,
        ui_rects_px: &mut Vec<(i32, i32, i32, i32)>,
        peek_animating: &mut bool,
    ) -> Option<Rect> {
        let BubbleRenderInput {
            stage,
            settings,
            daily,
            skin,
            docked,
            stage_w,
            stage_h,
            cat_win_x,
            cam_shift,
            paw_cat_mask_rect,
            reminder_cat_rect,
            office_scene_active,
            edge_carry_active,
            area_stage_bounds,
            ui_s,
            ppp,
            dt_anim,
        } = input;

        // Anchor the bubble to the visible pose, including the cropped office head and edge peek.
        let mut speech_rect = None;
        if let Some(b_data) = bubble.as_ref().filter(|_| !edge_carry_active).cloned() {
            let command_start = commands.len();
            let mut dismiss = false;
            let mut trigger_action: Option<BubbleAction> = None;
            let b_kind = b_data.visual_kind();
            let (event_ink, b_soft_bg, b_tag) = b_kind.style();
            let companion = b_kind == BubbleKind::Companion;
            let b_accent = if companion { skin.caramel } else { event_ink };
            let tag_bg = if companion || skin.is_dark {
                skin.selection_fill
            } else {
                b_soft_bg
            };
            let tag_ink = ensure_contrast_over(b_accent, tag_bg, 4.5);
            let _ = ui_s;
            let stage_zoom = stage_zoom_factor(settings.stage_scale);
            let b_s = if docked.is_some() {
                DOCKED_BUBBLE_DISPLAY_SCALE / stage_zoom
            } else {
                BUBBLE_DISPLAY_SCALE / stage_zoom
            };

            #[derive(Clone, Copy)]
            enum TailSide {
                Bottom(f32),
                Top(f32),
                Right(f32),
                Left(f32),
            }

            let gap = 8.0 * b_s;
            let edge_x = 7.0 * b_s;
            let edge_y = 6.0 * b_s;
            let (pivot, fixed_pos, max_bubble_w, tail_side, constrain_r, below_cat_mode) =
                match docked {
                    Some(EdgeDock::Right) => {
                        let min_anchor = (128.0 * b_s).min((reminder_cat_rect.min.x - gap).max(40.0 * b_s));
                        let pos_x = (reminder_cat_rect.min.x - gap).max(min_anchor);
                        let pos_y = safe_clamp_f32(
                            reminder_cat_rect.center().y,
                            44.0 * b_s,
                            stage_h - 44.0 * b_s,
                        );
                        let avail = (pos_x - 10.0 * b_s).max(40.0 * b_s);
                        let max_w = safe_clamp_f32(avail, (112.0 * b_s).min(avail), 214.0 * b_s);
                        let c_r = Rect::from_min_max(
                            Pos2::new(edge_x, edge_y),
                            Pos2::new(
                                (pos_x + 1.0 * b_s).max(edge_x + 1.0),
                                (stage_h - edge_y).max(edge_y + 1.0),
                            ),
                        );
                        (
                            egui::Align2::RIGHT_CENTER,
                            Pos2::new(pos_x, pos_y),
                            max_w,
                            TailSide::Right(pos_y),
                            c_r,
                            false,
                        )
                    }
                    Some(EdgeDock::Left) => {
                        let max_anchor = (stage_w - 128.0 * b_s)
                            .max((reminder_cat_rect.max.x + gap).min(stage_w - 40.0 * b_s));
                        let pos_x = (reminder_cat_rect.max.x + gap).min(max_anchor);
                        let pos_y = safe_clamp_f32(
                            reminder_cat_rect.center().y,
                            44.0 * b_s,
                            stage_h - 44.0 * b_s,
                        );
                        let avail = (stage_w - pos_x - 10.0 * b_s).max(40.0 * b_s);
                        let max_w = safe_clamp_f32(avail, (112.0 * b_s).min(avail), 214.0 * b_s);
                        let c_r = Rect::from_min_max(
                            Pos2::new(
                                (pos_x - 1.0 * b_s).min(stage_w - edge_x - 1.0),
                                edge_y,
                            ),
                            Pos2::new(stage_w - edge_x, (stage_h - edge_y).max(edge_y + 1.0)),
                        );
                        (
                            egui::Align2::LEFT_CENTER,
                            Pos2::new(pos_x, pos_y),
                            max_w,
                            TailSide::Left(pos_y),
                            c_r,
                            false,
                        )
                    }
                    Some(EdgeDock::Bottom) => {
                        let raw_head_x = reminder_cat_rect.center().x;
                        let avail = (stage_w - 18.0 * b_s).max(40.0 * b_s);
                        let max_w = safe_clamp_f32(avail, (140.0 * b_s).min(avail), 268.0 * b_s);
                        let half_lim = (max_w * 0.5)
                            .min((stage_w * 0.5 - 10.0 * b_s).max(0.0))
                            .max(0.0);
                        let anchor_x = safe_clamp_f32(
                            raw_head_x,
                            half_lim + 8.0 * b_s,
                            stage_w - half_lim - 8.0 * b_s,
                        );
                        let safe_top_limit = (reminder_cat_rect.top() - gap).max(34.0 * b_s);
                        let bubble_bottom_y = safe_top_limit;
                        let c_r = Rect::from_min_max(
                            Pos2::new(edge_x, edge_y),
                            Pos2::new((stage_w - edge_x).max(edge_x + 1.0), safe_top_limit),
                        );
                        (
                            egui::Align2::CENTER_BOTTOM,
                            Pos2::new(anchor_x, bubble_bottom_y),
                            max_w,
                            TailSide::Bottom(raw_head_x),
                            c_r,
                            false,
                        )
                    }
                    None => {
                        let cat_ear_top_y = reminder_cat_rect.top();
                        let raw_head_x = safe_clamp_f32(
                            if office_scene_active {
                                reminder_cat_rect.center().x
                            } else {
                                paw_cat_mask_rect.left()
                                    + stage.current_pose_face_u() * paw_cat_mask_rect.width()
                            },
                            reminder_cat_rect.left(),
                            reminder_cat_rect.right(),
                        );
                        let open_panel_rect = if !self.hide_beside_paw && self.paw_panel.open {
                            self.paw_panel.panel_rect().or_else(|| {
                                self.desktop_paw_layout
                                    .map(|l| l.panel_rect_world.translate(-cam_shift))
                                    .filter(|r| r.is_positive())
                            })
                        } else {
                            None
                        };

                        let panel_gap = 8.0 * b_s;
                        let min_side_w = 150.0 * b_s;
                        let min_above_h = 62.0 * b_s;
                        let mut min_x = edge_x;
                        let mut max_x = (stage_w - edge_x).max(edge_x + 160.0 * b_s);
                        let mut max_y_above = (cat_ear_top_y - gap).max(34.0 * b_s);
                        let mut force_below = false;

                        if let Some(pr) = open_panel_rect {
                            if pr.min.x >= cat_win_x + 20.0 {
                                if pr.min.x - panel_gap - min_x >= min_side_w {
                                    max_x = max_x.min(pr.min.x - panel_gap);
                                } else if pr.min.y - panel_gap >= min_above_h {
                                    max_y_above = max_y_above.min(pr.min.y - panel_gap);
                                } else {
                                    force_below = true;
                                }
                            } else if pr.max.x <= cat_win_x - 20.0 {
                                if max_x - (pr.max.x + panel_gap) >= min_side_w {
                                    min_x = min_x.max(pr.max.x + panel_gap);
                                } else if pr.min.y - panel_gap >= min_above_h {
                                    max_y_above = max_y_above.min(pr.min.y - panel_gap);
                                } else {
                                    force_below = true;
                                }
                            } else if pr.min.y - panel_gap >= min_above_h {
                                max_y_above = max_y_above.min(pr.min.y - panel_gap);
                            } else {
                                force_below = true;
                            }
                        }

                        let avail_w = (max_x - min_x).max(120.0 * b_s);
                        let max_w = avail_w.min(340.0 * b_s).max((120.0 * b_s).min(avail_w));
                        let half_lim = (max_w * 0.5).min(avail_w * 0.5 - 2.0 * b_s).max(0.0);
                        let anchor_x = safe_clamp_f32(
                            raw_head_x,
                            min_x + half_lim + 1.0 * b_s,
                            max_x - half_lim - 1.0 * b_s,
                        );

                        let below = reminder_cat_rect.bottom() + gap;
                        if (force_below || cat_ear_top_y < 48.0 * b_s)
                            && stage_h - below >= 68.0 * b_s
                        {
                            let top_y = below;
                            let c_r = Rect::from_min_max(
                                Pos2::new(min_x, (top_y - 2.0 * b_s).min(stage_h - 66.0 * b_s)),
                                Pos2::new(max_x, stage_h - edge_x),
                            );
                            (
                                egui::Align2::CENTER_TOP,
                                Pos2::new(anchor_x, top_y),
                                max_w,
                                TailSide::Top(raw_head_x),
                                c_r,
                                true,
                            )
                        } else {
                            let safe_bottom_limit = max_y_above.max(34.0 * b_s);
                            let bubble_bottom_y = safe_bottom_limit;
                            let c_r = Rect::from_min_max(
                                Pos2::new(min_x, edge_y),
                                Pos2::new(max_x, safe_bottom_limit),
                            );
                            (
                                egui::Align2::CENTER_BOTTOM,
                                Pos2::new(anchor_x, bubble_bottom_y),
                                max_w,
                                TailSide::Bottom(raw_head_x),
                                c_r,
                                false,
                            )
                        }
                    }
                };

            let raw_title = if b_data.title.trim().is_empty() {
                b_data.body.trim()
            } else {
                b_data.title.trim()
            };
            let sub_text = if b_data.title.trim().is_empty() {
                ""
            } else {
                b_data.body.trim()
            };
            let enough_vert = match docked {
                Some(EdgeDock::Bottom) => reminder_cat_rect.top() >= 88.0 * b_s,
                Some(_) => true,
                None => below_cat_mode || constrain_r.max.y >= 82.0 * b_s,
            };
            let rich_two_tier = !sub_text.is_empty() && enough_vert;

            let f_title = tfont(Surface::Bubble, TypeRole::Title2, b_s);
            let sub_fmt = tformat(Surface::Bubble, TypeRole::Body, b_s, skin.text_secondary);
            let f_sub = sub_fmt.font_id.clone();
            let tag_fmt = tformat(Surface::Bubble, TypeRole::Caption, b_s, tag_ink);
            let f_btn = tfont(Surface::Bubble, TypeRole::Callout, b_s);
            let f_snooze = tfont(Surface::Bubble, TypeRole::Footnote, b_s);

            let pad_x = (10.5 * b_s).round() as i8;
            let pad_y = if rich_two_tier {
                (7.0 * b_s).round() as i8
            } else {
                (5.0 * b_s).round() as i8
            };
            let max_inner_w = (max_bubble_w - (pad_x as f32) * 2.0 - 4.0 * b_s).max(100.0 * b_s);

            // 预测量按钮与文稿尺寸，保证短气泡紧凑贴身、长通知清晰分层且按钮与字形零裁切
            let m_painter = ctx.layer_painter(egui::LayerId::new(
                Order::Background,
                Id::new("bubble_measure_tmp"),
            ));
            let title_size = m_painter
                .layout_no_wrap(raw_title.to_string(), f_title.clone(), skin.text_primary)
                .size();
            let title_w = title_size.x;
            let sub_size = if rich_two_tier {
                m_painter
                    .layout_job(egui::text::LayoutJob::single_section(
                        sub_text.to_string(),
                        sub_fmt.clone(),
                    ))
                    .size()
            } else {
                Vec2::ZERO
            };
            let sub_w = sub_size.x;
            let (button_fill, btn_fg) = skin.primary_action_colors(skin.caramel);
            let button_edge = if skin.is_dark {
                Stroke::new(0.8 * b_s, skin.caramel)
            } else {
                Stroke::NONE
            };
            let has_action = b_data.action_label.is_some() && b_data.action.is_some();
            let (btn_w, btn_h) = b_data
                .action_label
                .as_ref()
                .filter(|_| b_data.action.is_some())
                .map(|lbl| {
                    let sz = m_painter
                        .layout_no_wrap(lbl.clone(), f_btn.clone(), btn_fg)
                        .size();
                    (sz.x + 18.0 * b_s, sz.y)
                })
                .unwrap_or((0.0, 0.0));
            let show_tag_pill = rich_two_tier && max_inner_w >= 210.0 * b_s;
            let tag_g = if show_tag_pill {
                Some(m_painter.layout_job(egui::text::LayoutJob::single_section(
                    b_tag.to_string(),
                    tag_fmt,
                )))
            } else {
                None
            };
            let tag_pill_w = tag_g
                .as_ref()
                .map(|g| g.size().x + 12.0 * b_s + 5.0 * b_s)
                .unwrap_or(0.0);
            let icon_box = if rich_two_tier {
                18.0 * b_s
            } else {
                15.0 * b_s
            };
            let gap_s = 5.5 * b_s;
            let item_spacing_y = 3.0 * b_s;
            let close_w = 16.0 * b_s;
            let row1_h = (21.0 * b_s).max(title_size.y + 2.0 * b_s).max(icon_box);
            let action_row_h = (22.0 * b_s).max(btn_h + 6.0 * b_s);
            let row2_h = action_row_h.max(sub_size.y);
            let single_row_h = (21.0 * b_s)
                .max(title_size.y + 2.0 * b_s)
                .max(btn_h + 5.0 * b_s);

            let show_snooze_links =
                has_action && self.bubble_can_snooze && rich_two_tier && max_inner_w >= 210.0 * b_s;
            let snooze_links_w = if show_snooze_links {
                let sw = m_painter
                    .layout_no_wrap("稍后".to_string(), f_snooze.clone(), skin.text_secondary)
                    .size()
                    .x;
                let dw = m_painter
                    .layout_no_wrap("忽略".to_string(), f_snooze.clone(), skin.text_secondary)
                    .size()
                    .x;
                sw + dw + 4.0 * b_s + gap_s * 2.0
            } else {
                0.0
            };
            let actions_total_w = if has_action {
                btn_w + snooze_links_w
            } else {
                0.0
            };
            let has_water_bar =
                b_kind == BubbleKind::Hydration && settings.water_goal_cups > 0 && docked.is_none();
            let water_bar_h = if has_water_bar {
                4.2 * b_s + item_spacing_y
            } else {
                0.0
            };
            let min_inner_w = (156.0 * b_s).min(max_inner_w);
            let (inner_w, stack_action_row, stacked_sub_rows) = if rich_two_tier {
                let r1_nat = icon_box + gap_s + tag_pill_w + title_w + gap_s + close_w + 4.0 * b_s;
                let r2_single_nat = sub_w
                    + if has_action {
                        actions_total_w + 8.0 * b_s
                    } else {
                        0.0
                    }
                    + 4.0 * b_s;
                if has_action && sub_w + actions_total_w + 8.0 * b_s > max_inner_w {
                    let stacked_nat = r1_nat
                        .max(sub_w + 4.0 * b_s)
                        .max(actions_total_w + 4.0 * b_s);
                    let stacked_w = safe_clamp_f32(stacked_nat, min_inner_w, max_inner_w);
                    let measure_sub_h = |max_rows: usize| -> f32 {
                        let mut job = egui::text::LayoutJob::single_section(
                            sub_text.to_string(),
                            sub_fmt.clone(),
                        );
                        job.wrap.max_width = stacked_w;
                        job.wrap.max_rows = max_rows;
                        job.wrap.break_anywhere = true;
                        m_painter.layout_job(job).size().y
                    };
                    let sub_h_2 = measure_sub_h(2);
                    let sub_h_1 = measure_sub_h(1);
                    let base_h = (pad_y as f32) * 2.0
                        + 3.0 * b_s
                        + row1_h
                        + water_bar_h
                        + item_spacing_y;
                    let row3_gap = 4.0 * b_s;
                    let est_h_2 = base_h + sub_h_2 + row3_gap + action_row_h;
                    let est_h_1 = base_h + sub_h_1 + row3_gap + action_row_h;
                    let avail_h = constrain_r.height();
                    if est_h_2 <= avail_h {
                        (stacked_w, true, 2usize)
                    } else if est_h_1 <= avail_h {
                        (stacked_w, true, 1usize)
                    } else {
                        (max_inner_w, false, 1usize)
                    }
                } else {
                    let w = safe_clamp_f32(r1_nat.max(r2_single_nat), min_inner_w, max_inner_w);
                    (w, false, 1usize)
                }
            } else {
                let nat = icon_box
                    + gap_s
                    + title_w
                    + if btn_w > 0.0 { gap_s + btn_w } else { 0.0 }
                    + gap_s
                    + close_w
                    + 4.0 * b_s;
                (
                    safe_clamp_f32(nat, (72.0 * b_s).min(max_inner_w), max_inner_w),
                    false,
                    1usize,
                )
            };

            if !self.bubble_was_open {
                self.bubble_was_open = true;
                self.bubble_spring_t = 0.0;
                self.bubble_spring_vel = 0.0;
            }
            if step_spring_1d(
                &mut self.bubble_spring_t,
                &mut self.bubble_spring_vel,
                1.0,
                dt_anim,
                SpringPreset::PANEL_OPEN,
                0.005,
                settings.paw_reduce_motion,
            ) {
                *peek_animating = true;
                ctx.request_repaint();
            }
            let spring_pos = fixed_pos
                + Vec2::new(
                    0.0,
                    (if below_cat_mode { -3.2 } else { 3.2 })
                        * b_s
                        * (1.0 - self.bubble_spring_t),
                );

            set_active_drawer_scale(ctx, b_s);
            let area_resp = egui::Area::new(Id::new("jinbao_speech_bubble"))
                .fade_in(false)
                .order(Order::Foreground)
                .pivot(pivot)
                .fixed_pos(spring_pos)
                .constrain_to(constrain_r)
                .show(ctx, |ui| {
                    ui.set_max_width(max_bubble_w);
                    ui.spacing_mut().interact_size *= b_s;
                    ui.spacing_mut().button_padding = Vec2::new(8.0 * b_s, 3.0 * b_s);
                    let bg_painter = ui.painter().clone();
                    let shadow_slot = reserve_card_shadow(&bg_painter);
                    let c_rad = if rich_two_tier {
                        14.0 * b_s
                    } else {
                        15.0 * b_s
                    };
                    let bubble_border = skin.bubble_border;
                    let bubble_fill = skin.bubble_surface;
                    let frame = egui::Frame::NONE
                        .fill(bubble_fill)
                        .stroke(Stroke::new(0.9 * b_s, bubble_border))
                        .corner_radius(c_rad)
                        .inner_margin(egui::Margin::symmetric(pad_x, pad_y));
                    let inner = frame.show(ui, |ui| {
                        ui.set_width(inner_w);
                        ui.set_max_width(inner_w);
                        ui.spacing_mut().item_spacing = Vec2::new(gap_s, item_spacing_y);

                        if rich_two_tier {
                            // Row 1: 语义圆章 + (可选)分类标签胶囊 + 自适应截断主标题 | 右侧关闭按钮
                            let mut row1_act_clicked = false;
                            let mut row1_close_clicked = false;
                            split_row_right_first(
                                ui,
                                row1_h,
                                |ui| {
                                    let icon_r = ui
                                        .allocate_exact_size(Vec2::splat(icon_box), Sense::hover())
                                        .0;
                                    paint_bubble_kind_icon(
                                        ui.painter(),
                                        icon_r.center(),
                                        b_s,
                                        b_kind,
                                        &b_data.action,
                                    );

                                    if let Some(tg) = &tag_g {
                                        let pill_size = Vec2::new(
                                            tg.size().x + 11.0 * b_s,
                                            (tg.size().y + 3.5 * b_s).max(16.5 * b_s),
                                        );
                                        let (t_rect, _) =
                                            ui.allocate_exact_size(pill_size, Sense::hover());
                                        ui.painter().rect_filled(t_rect, 6.0 * b_s, tag_bg);
                                        paint_crisp_galley(
                                            ui.painter(),
                                            t_rect.center() - tg.size() * 0.5,
                                            tg.clone(),
                                            tag_ink,
                                        );
                                    }

                                    let text_sense = if b_data.action.is_some() {
                                        Sense::click()
                                    } else {
                                        Sense::hover()
                                    };
                                    let lbl_resp = ui.add(
                                        egui::Label::new(
                                            egui::RichText::new(raw_title)
                                                .font(f_title.clone())
                                                .color(skin.text_primary),
                                        )
                                        .truncate()
                                        .sense(text_sense),
                                    );
                                    if b_data.action.is_some() && lbl_resp.hovered() {
                                        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                                    }
                                    if b_data.action.is_some() && lbl_resp.clicked() {
                                        row1_act_clicked = true;
                                    }
                                },
                                |ui| {
                                    if paint_bubble_close_btn(
                                        ui,
                                        Vec2::new(16.0 * b_s, 17.0 * b_s),
                                        b_s,
                                        skin,
                                    )
                                    .clicked()
                                    {
                                        row1_close_clicked = true;
                                    }
                                },
                            );
                            if row1_act_clicked {
                                if let Some(act) = &b_data.action {
                                    trigger_action = Some(act.clone());
                                    dismiss = true;
                                }
                            }
                            if row1_close_clicked {
                                dismiss = true;
                            }

                            // 饮水提醒专属微进度条（直观展示今日喝水目标进度）
                            if has_water_bar {
                                let frac = (daily.water_cups as f32
                                    / settings.water_goal_cups.max(1) as f32)
                                    .clamp(0.0, 1.0);
                                let (bar_r, _) = ui.allocate_exact_size(
                                    Vec2::new(inner_w, 4.2 * b_s),
                                    Sense::hover(),
                                );
                                ui.painter().rect_filled(bar_r, 2.1 * b_s, skin.rail_track);
                                if frac > 0.0 {
                                    let fill_w = (bar_r.width() * frac).max(5.0 * b_s);
                                    ui.painter().rect_filled(
                                        Rect::from_min_size(
                                            bar_r.min,
                                            Vec2::new(fill_w, bar_r.height()),
                                        ),
                                        2.1 * b_s,
                                        skin.caramel,
                                    );
                                }
                            }

                            // 副标题与主题主操作按钮（宽裕时同排展示，避免拥挤截断时自动分两层：副标题全宽折行 + 动作区右对齐）。
                            if has_action {
                                let mut row2_sub_clicked = false;
                                let mut row2_btn_clicked = false;
                                let paint_action_controls = |ui: &mut egui::Ui| {
                                    if let (Some(lbl), Some(_)) =
                                        (&b_data.action_label, &b_data.action)
                                    {
                                        let act_btn = ui
                                            .add(
                                                egui::Button::new(
                                                    egui::RichText::new(lbl)
                                                        .font(f_btn.clone())
                                                        .color(btn_fg),
                                                )
                                                .fill(button_fill)
                                                .stroke(button_edge)
                                                .corner_radius(10.5 * b_s)
                                                .min_size(Vec2::new(0.0, 21.0 * b_s)),
                                            )
                                            .on_hover_cursor(CursorIcon::PointingHand);
                                        if act_btn.clicked() {
                                            row2_btn_clicked = true;
                                        }
                                    }
                                    if show_snooze_links {
                                        if ui
                                            .add(
                                                egui::Button::new(
                                                    egui::RichText::new("忽略")
                                                        .font(f_snooze.clone())
                                                        .color(skin.text_secondary),
                                                )
                                                .frame(false)
                                                .min_size(Vec2::new(0.0, 18.0 * b_s)),
                                            )
                                            .on_hover_cursor(CursorIcon::PointingHand)
                                            .clicked()
                                        {
                                            commands.push(StageCommand::DismissActiveReminder);
                                            dismiss = true;
                                        }
                                        if ui
                                            .add(
                                                egui::Button::new(
                                                    egui::RichText::new("稍后")
                                                        .font(f_snooze.clone())
                                                        .color(skin.text_secondary),
                                                )
                                                .frame(false)
                                                .min_size(Vec2::new(0.0, 18.0 * b_s)),
                                            )
                                            .on_hover_cursor(CursorIcon::PointingHand)
                                            .clicked()
                                        {
                                            commands.push(StageCommand::SnoozeActiveBubble);
                                            dismiss = true;
                                        }
                                    }
                                };
                                if stack_action_row {
                                    let mut sub_job = egui::text::LayoutJob::single_section(
                                        sub_text.to_string(),
                                        sub_fmt.clone(),
                                    );
                                    sub_job.wrap.max_width = inner_w;
                                    sub_job.wrap.max_rows = stacked_sub_rows;
                                    sub_job.wrap.break_anywhere = true;
                                    let s_resp =
                                        ui.add(egui::Label::new(sub_job).sense(Sense::click()));
                                    if s_resp.hovered() {
                                        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                                    }
                                    if s_resp.clicked() {
                                        row2_sub_clicked = true;
                                    }
                                    ui.add_space(1.0 * b_s);
                                    ui.allocate_ui_with_layout(
                                        Vec2::new(inner_w, action_row_h),
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        paint_action_controls,
                                    );
                                } else {
                                    split_row_right_first(
                                        ui,
                                        row2_h,
                                        |ui| {
                                            let sub_job = egui::text::LayoutJob::single_section(
                                                sub_text.to_string(),
                                                sub_fmt.clone(),
                                            );
                                            let s_resp = ui.add(
                                                egui::Label::new(sub_job)
                                                    .truncate()
                                                    .sense(Sense::click()),
                                            );
                                            if s_resp.hovered() {
                                                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                                            }
                                            if s_resp.clicked() {
                                                row2_sub_clicked = true;
                                            }
                                        },
                                        paint_action_controls,
                                    );
                                }
                                if row2_sub_clicked || row2_btn_clicked {
                                    if let Some(act) = &b_data.action {
                                        trigger_action = Some(act.clone());
                                        dismiss = true;
                                    }
                                }
                            } else if b_kind == BubbleKind::Companion {
                                let (mut tw_job, tw_anim) = typewriter_companion_job(
                                    ui.ctx(),
                                    Id::new("peeko_companion_sub_tw"),
                                    sub_text,
                                    f_sub.clone(),
                                    skin.text_secondary,
                                    settings.paw_reduce_motion,
                                );
                                for sec in &mut tw_job.sections {
                                    sec.format.line_height = sub_fmt.line_height;
                                }
                                tw_job.wrap.max_width = inner_w;
                                tw_job.wrap.max_rows = if constrain_r.height() >= 108.0 * b_s {
                                    2
                                } else {
                                    1
                                };
                                tw_job.wrap.break_anywhere = true;
                                if tw_anim {
                                    *peek_animating = true;
                                }
                                ui.add(egui::Label::new(tw_job));
                            } else {
                                let mut sub_job = egui::text::LayoutJob::single_section(
                                    sub_text.to_string(),
                                    sub_fmt.clone(),
                                );
                                sub_job.wrap.max_width = inner_w;
                                sub_job.wrap.max_rows = if constrain_r.height() >= 108.0 * b_s {
                                    2
                                } else {
                                    1
                                };
                                sub_job.wrap.break_anywhere = true;
                                ui.add(egui::Label::new(sub_job));
                            }
                        } else {
                            // 紧凑单层胶囊（轻量打卡反馈 / 窄视口过渡帧 / 贴边精简态）：绝不折行挤压、按钮零裁切
                            let mut single_lbl_clicked = false;
                            let mut single_close_clicked = false;
                            let mut single_btn_clicked = false;
                            split_row_right_first(
                                ui,
                                single_row_h,
                                |ui| {
                                    let icon_r = ui
                                        .allocate_exact_size(Vec2::splat(icon_box), Sense::hover())
                                        .0;
                                    paint_bubble_kind_icon(
                                        ui.painter(),
                                        icon_r.center(),
                                        b_s * 0.90,
                                        b_kind,
                                        &b_data.action,
                                    );
                                    let text_sense = if b_data.action.is_some() {
                                        Sense::click()
                                    } else {
                                        Sense::hover()
                                    };
                                    let lbl_resp = if b_kind == BubbleKind::Companion {
                                        let (tw_job, tw_anim) = typewriter_companion_job(
                                            ui.ctx(),
                                            Id::new("peeko_companion_title_tw"),
                                            raw_title,
                                            f_title.clone(),
                                            skin.text_primary,
                                            settings.paw_reduce_motion,
                                        );
                                        if tw_anim {
                                            *peek_animating = true;
                                        }
                                        ui.add(
                                            egui::Label::new(tw_job).truncate().sense(text_sense),
                                        )
                                    } else {
                                        ui.add(
                                            egui::Label::new(
                                                egui::RichText::new(raw_title)
                                                    .font(f_title.clone())
                                                    .color(skin.text_primary),
                                            )
                                            .truncate()
                                            .sense(text_sense),
                                        )
                                    };
                                    if b_data.action.is_some() && lbl_resp.hovered() {
                                        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                                    }
                                    if b_data.action.is_some() && lbl_resp.clicked() {
                                        single_lbl_clicked = true;
                                    }
                                },
                                |ui| {
                                    if paint_bubble_close_btn(
                                        ui,
                                        Vec2::new(14.0 * b_s, 16.0 * b_s),
                                        b_s,
                                        skin,
                                    )
                                    .clicked()
                                    {
                                        single_close_clicked = true;
                                    }
                                    if let (Some(lbl), Some(_)) =
                                        (&b_data.action_label, &b_data.action)
                                    {
                                        let act_btn = ui
                                            .add(
                                                egui::Button::new(
                                                    egui::RichText::new(lbl)
                                                        .font(f_btn.clone())
                                                        .color(btn_fg),
                                                )
                                                .fill(button_fill)
                                                .stroke(button_edge)
                                                .corner_radius(10.0 * b_s)
                                                .min_size(Vec2::new(0.0, 20.0 * b_s)),
                                            )
                                            .on_hover_cursor(CursorIcon::PointingHand);
                                        if act_btn.clicked() {
                                            single_btn_clicked = true;
                                        }
                                    }
                                },
                            );
                            if single_lbl_clicked || single_btn_clicked {
                                if let Some(act) = &b_data.action {
                                    trigger_action = Some(act.clone());
                                    dismiss = true;
                                }
                            }
                            if single_close_clicked {
                                dismiss = true;
                            }
                        }
                    });
                    let r = inner.response.rect;
                    commit_card_shadow(&bg_painter, shadow_slot, r, c_rad);

                    // 尾尖沿用气泡底色和边框。
                    let tail_stroke = Stroke::new(0.95 * b_s, bubble_border);
                    match tail_side {
                        TailSide::Bottom(target_x) => {
                            let tail_x = safe_clamp_centered(
                                target_x,
                                r.min.x + 16.0 * b_s,
                                r.max.x - 16.0 * b_s,
                                r.center().x,
                            );
                            let tail_fill = vec![
                                Pos2::new(tail_x - 5.2 * b_s, r.max.y - 1.4 * b_s),
                                Pos2::new(tail_x + 5.2 * b_s, r.max.y - 1.4 * b_s),
                                Pos2::new(tail_x, r.max.y + 5.2 * b_s),
                            ];
                            ui.painter().add(epaint::Shape::convex_polygon(
                                tail_fill,
                                bubble_fill,
                                Stroke::NONE,
                            ));
                            ui.painter().line_segment(
                                [
                                    Pos2::new(tail_x - 5.0 * b_s, r.max.y - 0.4 * b_s),
                                    Pos2::new(tail_x, r.max.y + 5.2 * b_s),
                                ],
                                tail_stroke,
                            );
                            ui.painter().line_segment(
                                [
                                    Pos2::new(tail_x, r.max.y + 5.2 * b_s),
                                    Pos2::new(tail_x + 5.0 * b_s, r.max.y - 0.4 * b_s),
                                ],
                                tail_stroke,
                            );
                        }
                        TailSide::Top(target_x) => {
                            let tail_x = safe_clamp_centered(
                                target_x,
                                r.min.x + 16.0 * b_s,
                                r.max.x - 16.0 * b_s,
                                r.center().x,
                            );
                            let tail_fill = vec![
                                Pos2::new(tail_x - 5.2 * b_s, r.min.y + 1.4 * b_s),
                                Pos2::new(tail_x + 5.2 * b_s, r.min.y + 1.4 * b_s),
                                Pos2::new(tail_x, r.min.y - 5.2 * b_s),
                            ];
                            ui.painter().add(epaint::Shape::convex_polygon(
                                tail_fill,
                                bubble_fill,
                                Stroke::NONE,
                            ));
                            ui.painter().line_segment(
                                [
                                    Pos2::new(tail_x - 5.0 * b_s, r.min.y + 0.4 * b_s),
                                    Pos2::new(tail_x, r.min.y - 5.2 * b_s),
                                ],
                                tail_stroke,
                            );
                            ui.painter().line_segment(
                                [
                                    Pos2::new(tail_x, r.min.y - 5.2 * b_s),
                                    Pos2::new(tail_x + 5.0 * b_s, r.min.y + 0.4 * b_s),
                                ],
                                tail_stroke,
                            );
                        }
                        TailSide::Right(target_y) => {
                            let tail_y = safe_clamp_centered(
                                target_y,
                                r.min.y + 10.0 * b_s,
                                r.max.y - 10.0 * b_s,
                                r.center().y,
                            );
                            let tail_fill = vec![
                                Pos2::new(r.max.x - 1.4 * b_s, tail_y - 4.8 * b_s),
                                Pos2::new(r.max.x + 5.2 * b_s, tail_y),
                                Pos2::new(r.max.x - 1.4 * b_s, tail_y + 4.8 * b_s),
                            ];
                            ui.painter().add(epaint::Shape::convex_polygon(
                                tail_fill,
                                bubble_fill,
                                Stroke::NONE,
                            ));
                            ui.painter().line_segment(
                                [
                                    Pos2::new(r.max.x - 0.4 * b_s, tail_y - 4.6 * b_s),
                                    Pos2::new(r.max.x + 5.2 * b_s, tail_y),
                                ],
                                tail_stroke,
                            );
                            ui.painter().line_segment(
                                [
                                    Pos2::new(r.max.x + 5.2 * b_s, tail_y),
                                    Pos2::new(r.max.x - 0.4 * b_s, tail_y + 4.6 * b_s),
                                ],
                                tail_stroke,
                            );
                        }
                        TailSide::Left(target_y) => {
                            let tail_y = safe_clamp_centered(
                                target_y,
                                r.min.y + 10.0 * b_s,
                                r.max.y - 10.0 * b_s,
                                r.center().y,
                            );
                            let tail_fill = vec![
                                Pos2::new(r.min.x + 1.4 * b_s, tail_y - 4.8 * b_s),
                                Pos2::new(r.min.x - 5.2 * b_s, tail_y),
                                Pos2::new(r.min.x + 1.4 * b_s, tail_y + 4.8 * b_s),
                            ];
                            ui.painter().add(epaint::Shape::convex_polygon(
                                tail_fill,
                                bubble_fill,
                                Stroke::NONE,
                            ));
                            ui.painter().line_segment(
                                [
                                    Pos2::new(r.min.x + 0.4 * b_s, tail_y - 4.6 * b_s),
                                    Pos2::new(r.min.x - 5.2 * b_s, tail_y),
                                ],
                                tail_stroke,
                            );
                            ui.painter().line_segment(
                                [
                                    Pos2::new(r.min.x - 5.2 * b_s, tail_y),
                                    Pos2::new(r.min.x + 0.4 * b_s, tail_y + 4.6 * b_s),
                                ],
                                tail_stroke,
                            );
                        }
                    }
                });
            set_active_drawer_scale(ctx, 1.0);

            let b_rect = area_resp.response.rect;
            speech_rect = Some(b_rect);
            let pad_near = 3.0 * b_s;
            let pad_tail = 6.0 * b_s;
            let hit_rect = match docked {
                Some(EdgeDock::Right) => Rect::from_min_max(
                    b_rect.min - Vec2::splat(pad_near),
                    Pos2::new(b_rect.max.x + pad_tail, b_rect.max.y + pad_near),
                ),
                Some(EdgeDock::Left) => Rect::from_min_max(
                    Pos2::new(b_rect.min.x - pad_tail, b_rect.min.y - pad_near),
                    b_rect.max + Vec2::splat(pad_near),
                ),
                _ => Rect::from_min_max(
                    b_rect.min - Vec2::splat(pad_near),
                    Pos2::new(b_rect.max.x + pad_near, b_rect.max.y + pad_tail),
                ),
            }
            .intersect(area_stage_bounds);
            if hit_rect.is_positive() {
                ui_rects_px.push(rect_to_px(hit_rect, ppp));
            }

            if let Some(act) = trigger_action {
                match act {
                    BubbleAction::DrinkWater => commands.push(StageCommand::DrinkWater),
                    BubbleAction::DoStretch => commands.push(StageCommand::ConfirmUserStretched),
                    BubbleAction::MarkCareTask(id) => commands.push(StageCommand::MarkCareDone(id)),
                    BubbleAction::CompleteTodo(id) => commands.push(StageCommand::CompleteTodo(id)),
                    BubbleAction::OpenDrawer(d) => *active_drawer = Some(d),
                    BubbleAction::OpenMessenger(u) => {
                        commands.push(StageCommand::OpenMessenger(u))
                    }
                    BubbleAction::OpenCalendar(_) => {
                        commands.push(StageCommand::OpenPawPanel(Some(
                            crate::config::PawTab::Calendar,
                        )));
                    }
                    BubbleAction::CopyOtp(code) => {
                        commands.push(StageCommand::CopyOtp(code));
                    }
                    BubbleAction::OpenLocalPath(path) => {
                        commands.push(StageCommand::OpenLocalPath(path));
                    }
                    BubbleAction::OpenAiSession {
                        provider,
                        thread_id,
                    } => {
                        commands.push(StageCommand::OpenAiSession {
                            provider,
                            thread_id,
                        });
                    }
                    BubbleAction::OpenAiQuota => {
                        commands.push(StageCommand::OpenPawPanel(Some(
                            crate::config::PawTab::AiQuota,
                        )));
                    }
                    BubbleAction::UndockFromEdge => {
                        commands.push(StageCommand::SetEdgeDock(None));
                    }
                    BubbleAction::PluginAction {
                        plugin_id,
                        action_id,
                        payload,
                    } => {
                        commands.push(StageCommand::InvokePluginAction {
                            plugin_id,
                            action_id,
                            payload,
                        });
                    }
                    BubbleAction::ContextAction(action) => {
                        commands.push(StageCommand::ExecuteContextAction(action));
                    }
                }
            }
            if let Some(key) = &self.pet_reminder_key {
                let actions = commands.split_off(command_start);
                commands.extend(actions.into_iter().map(|action| {
                    StageCommand::ResolveReminder {
                        key: key.clone(),
                        action: Box::new(action),
                    }
                }));
            }
            if dismiss {
                *bubble = None;
                self.bubble_was_open = false;
            }
        } else {
            self.bubble_was_open = false;
        }

        speech_rect
    }

    #[allow(dead_code)]
    pub(super) fn render_pet_reminder_strip(
        &self,
        ctx: &egui::Context,
        pet_items: Vec<crate::ui::paw_panel::PawBagPendingItem>,
        input: PetReminderStripInput<'_>,
        commands: &mut Vec<StageCommand>,
        ui_rects_px: &mut Vec<(i32, i32, i32, i32)>,
    ) {
        let PetReminderStripInput {
            stage_w,
            stage_h,
            stage_scale,
            ppp,
            reminder_cat_rect,
            speech_rect,
            skin,
            active_drawer_open,
            edge_carry_active,
        } = input;

        if !pet_items.is_empty()
            && !self.dragging_window
            && !active_drawer_open
            && !edge_carry_active
        {
            let stage_bounds = Rect::from_min_size(Pos2::ZERO, Vec2::new(stage_w, stage_h));
            let s_strip = REMINDER_STRIP_DISPLAY_SCALE / stage_zoom_factor(stage_scale);
            let icon_size = 22.0 * s_strip;
            let icon_gap = 4.0 * s_strip;
            let pad_x = (6.0 * s_strip).round() as i8;
            let pad_y = (3.0 * s_strip).round() as i8;
            let scroll_limit = safe_clamp_f32(
                stage_w - 32.0 * s_strip,
                60.0 * s_strip,
                148.0 * s_strip,
            );
            let content_width = pet_items.len() as f32 * (icon_size + icon_gap) - icon_gap;
            let size = Vec2::new(
                content_width.min(scroll_limit) + f32::from(pad_x) * 2.0,
                icon_size + f32::from(pad_y) * 2.0,
            );
            let safe = stage_bounds.shrink(4.0 * s_strip);
            let pet_rect = reminder_cat_rect;
            let center_x = safe_clamp_f32(
                pet_rect.center().x,
                safe.left() + size.x * 0.5,
                safe.right() - size.x * 0.5,
            );
            let side_y = safe_clamp_f32(
                pet_rect.top() + (pet_rect.height() - size.y).max(0.0) * 0.25,
                safe.top(),
                safe.bottom() - size.y,
            );
            let gap = 5.0 * s_strip;
            let above = Pos2::new(center_x, pet_rect.top() - size.y - gap);
            let below = Pos2::new(center_x, pet_rect.bottom() + gap);
            let left = Pos2::new(pet_rect.left() - size.x * 0.5 - gap, side_y);
            let right = Pos2::new(pet_rect.right() + size.x * 0.5 + gap, side_y);
            let (inside, outside) = if pet_rect.center().x < safe.center().x {
                (right, left)
            } else {
                (left, right)
            };
            let near_pet = if speech_rect.is_some() {
                [inside, outside, above, below]
            } else {
                [above, inside, outside, below]
            };
            let position = near_pet.into_iter().find(|pos| {
                let rect = Rect::from_min_size(*pos - Vec2::new(size.x * 0.5, 0.0), size);
                let (left, top, right, bottom) = rect_to_px(rect.expand(3.0 * s_strip), ppp);
                safe.contains_rect(rect)
                    && ui_rects_px.iter().all(|&(l, t, r, b)| {
                        right <= l || left >= r || bottom <= t || top >= b
                    })
            });
            if let Some(position) = position {
                let area = egui::Area::new(Id::new("peeko_pet_message_strip"))
                    .order(Order::Foreground)
                    .pivot(egui::Align2::CENTER_TOP)
                    .fixed_pos(position)
                    .default_size(size)
                    .constrain_to(safe)
                    .fade_in(false)
                    .show(ctx, |ui| {
                        ui.spacing_mut().interact_size *= s_strip;
                        let bg_p = ui.painter().clone();
                        let surf_slot = bg_p.add(egui::Shape::Noop);
                        let inner = egui::Frame::NONE
                            .fill(Color32::TRANSPARENT)
                            .stroke(Stroke::NONE)
                            .corner_radius(size.y * 0.5)
                            .inner_margin(egui::Margin::symmetric(pad_x, pad_y))
                            .show(ui, |ui| {
                                ui.spacing_mut().item_spacing.x = icon_gap;
                                egui::ScrollArea::horizontal()
                                    .max_width(scroll_limit)
                                    .min_scrolled_width(0.0)
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            for item in pet_items {
                                                let rect = ui
                                                    .allocate_exact_size(
                                                        Vec2::splat(icon_size),
                                                        Sense::hover(),
                                                    )
                                                    .0;
                                                let response = ui.interact(
                                                    rect,
                                                    ui.id().with(&item.key),
                                                    Sense::click(),
                                                );
                                                if response.hovered() {
                                                    ui.painter().rect_filled(
                                                        rect,
                                                        6.0 * s_strip,
                                                        skin.hover_fill,
                                                    );
                                                }
                                                crate::ui::theme::paint_semantic_event_badge(
                                                    ui.painter(),
                                                    rect.center(),
                                                    rect.height() * 0.40,
                                                    item.icon,
                                                    1.0,
                                                    item.is_messenger(),
                                                );
                                                let response = response
                                                    .on_hover_cursor(CursorIcon::PointingHand);
                                                if response.clicked() {
                                                    if let crate::ui::paw_panel::PawBagAction::OpenMessenger(target) = item.action {
                                                        commands.push(StageCommand::OpenMessenger(target));
                                                    } else {
                                                        commands.push(StageCommand::ReviewPetReminder(item));
                                                    }
                                                }
                                            }
                                        });
                                    });
                            });
                        let sr = inner.response.rect;
                        bg_p.set(
                            surf_slot,
                            egui::Shape::Vec(build_live_liquid_glass_shell_shapes(
                                ctx,
                                sr,
                                sr.height() * 0.5,
                                skin,
                                s_strip,
                                1.0,
                            )),
                        );
                    });
                let visible = area.response.rect.intersect(stage_bounds);
                if visible.is_positive() {
                    ui_rects_px.push(rect_to_px(visible, ppp));
                }
            }
        }
    }
}

/// 纯矢量气泡关闭按钮：双对角抗锯齿线段居中绘制，零字体字形依赖。
fn paint_bubble_close_btn(
    ui: &mut egui::Ui,
    size: Vec2,
    b_s: f32,
    skin: &DesktopSkinPalette,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    resp.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), "关闭")
    });
    if ui.is_rect_visible(rect) {
        let hov = resp.hovered();
        if hov {
            ui.painter().circle_filled(
                rect.center(),
                (size.x.min(size.y) * 0.5).max(7.0 * b_s),
                skin.hover_fill,
            );
        }
        let col = if hov {
            skin.text_primary
        } else {
            skin.text_secondary
        };
        let c = rect.center();
        let half = 3.2 * b_s;
        let stroke = Stroke::new(1.5 * b_s, col);
        ui.painter()
            .line_segment([c - Vec2::splat(half), c + Vec2::splat(half)], stroke);
        ui.painter().line_segment(
            [Pos2::new(c.x - half, c.y + half), Pos2::new(c.x + half, c.y - half)],
            stroke,
        );
    }
    resp.on_hover_cursor(CursorIcon::PointingHand)
}
