use super::{ActiveDrawer, StageCommand, StageRenderer};
use crate::assist::mail_otp::{MailConnectionPhase, MailStatusSnapshot};
use crate::assist::safe_clipboard::{
    classify_clip_text, clip_line_count, copy_from_history, preview_single_line, ClipKind,
    SafeClipboardService,
};
use crate::assist::{drag_file_out, open_file_or_reveal};
use crate::care::WeatherPairSnapshot;
use crate::config::{
    Activity, DailyState, EdgeDock, PetDisplayMode, Settings, SittingAction, TodoEdit,
};
use crate::pet::behavior::StageEvaluator;
use crate::shell::native_stage::{rect_to_px, COMPACT_STAGE_H, COMPACT_STAGE_W};
use crate::ui::motion::{step_spring_1d, SpringPreset};
use crate::ui::office::desk as office_desk;
use crate::ui::theme::{
    active_desktop_skin, active_drawer_scale, apply_base_text_styles,
    build_live_liquid_glass_shell_shapes, chip_button, commit_card_shadow, ensure_contrast_over,
    paint_crisp_galley, paint_desktop_panel_decor, paint_liquid_hairline,
    paint_treasure_bag_cushion, pill_action_button, reserve_card_shadow, set_active_drawer_scale,
    tfont, tfont_w, DesktopSkinPalette, PawBagIcon, PawCushionStyle, Surface, TypeRole, Weight,
};
use chrono::{DateTime, Local};
use eframe::egui::{
    self, Color32, CursorIcon, Id, Order, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2,
};

const NEST_DRAWER_SIZE: Vec2 = Vec2::new(226.0, 180.0);
const NEST_CONTENT_SCALE: f32 = 0.69;

const fn nest_drawer_height(mode: PetDisplayMode) -> f32 {
    match mode {
        PetDisplayMode::Daily => NEST_DRAWER_SIZE.y,
        PetDisplayMode::Office => 126.0,
        PetDisplayMode::Docked => 116.0,
        PetDisplayMode::Hidden => 96.0,
    }
}

#[inline]
fn safe_clamp_f32(val: f32, lo: f32, hi: f32) -> f32 {
    let lo = if lo.is_finite() { lo } else { 0.0 };
    let hi = if hi.is_finite() { hi.max(lo) } else { lo };
    if val.is_finite() {
        val.clamp(lo, hi)
    } else {
        lo
    }
}

pub(super) struct DrawerRenderInput<'a> {
    pub(super) now: DateTime<Local>,
    pub(super) stage: &'a StageEvaluator,
    pub(super) settings: &'a Settings,
    pub(super) weather: &'a WeatherPairSnapshot,
    pub(super) clip_svc: &'a SafeClipboardService,
    pub(super) mail_snap: &'a MailStatusSnapshot,
    pub(super) skin: &'a DesktopSkinPalette,
    pub(super) docked: Option<EdgeDock>,
    pub(super) is_narrow: bool,
    pub(super) stage_w: f32,
    pub(super) stage_h: f32,
    pub(super) cat_win_x: f32,
    pub(super) visible_cat_rect: Rect,
    pub(super) office_scene: Option<office_desk::DeskLayout>,
    pub(super) drawer_anchor_bar: Option<Rect>,
    pub(super) edge_carry_active: bool,
    pub(super) over_dock_or_prop: bool,
    pub(super) pointer_pressed: bool,
    pub(super) cursor_in_window: Option<Pos2>,
    pub(super) ui_s: f32,
    pub(super) ppp: f32,
    pub(super) dt_anim: f32,
}

impl StageRenderer {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_active_drawer(
        &mut self,
        ctx: &egui::Context,
        input: DrawerRenderInput<'_>,
        daily: &mut DailyState,
        active_drawer: &mut Option<ActiveDrawer>,
        commands: &mut Vec<StageCommand>,
        ui_rects_px: &mut Vec<(i32, i32, i32, i32)>,
        editing_text: &mut bool,
        peek_animating: &mut bool,
    ) {
        let DrawerRenderInput {
            now,
            stage,
            settings,
            weather,
            clip_svc,
            mail_snap,
            skin,
            docked,
            is_narrow,
            stage_w,
            stage_h,
            cat_win_x,
            visible_cat_rect,
            office_scene,
            drawer_anchor_bar,
            edge_carry_active,
            over_dock_or_prop,
            pointer_pressed,
            cursor_in_window,
            ui_s,
            ppp,
            dt_anim,
        } = input;

        // 3. 三大弹出式温馨抽屉（动作与专注 / 饮水与养宠管家 / 收纳与待办，锚定在底部悬浮栏上方绝不遮挡且零裁切）
        if active_drawer.is_none() {
            self.drawer_warmup_frames = 0;
            self.last_drawer_open = None;
        }
        let screen_r = ctx.screen_rect();
        // RawInput can keep the previous client size for one frame after native resize.
        let nest_mounted =
            *active_drawer == Some(ActiveDrawer::Bed) && self.last_drawer_open == *active_drawer;
        let drawer_viewport_ready = self.viewport.is_none()
            || (stage_h >= COMPACT_STAGE_H - 1.0
                && stage_w >= COMPACT_STAGE_W - 1.0
                && (nest_mounted
                    || (screen_r.height() >= COMPACT_STAGE_H - 2.0
                        && screen_r.width() >= COMPACT_STAGE_W - 2.0)));
        let need_warmup_settle = self.viewport.is_some() && self.drawer_warmup_frames < 1;
        if active_drawer.is_some() && (!drawer_viewport_ready || need_warmup_settle) {
            if !drawer_viewport_ready {
                self.drawer_warmup_frames = 0;
            } else {
                self.drawer_warmup_frames = self.drawer_warmup_frames.saturating_add(1);
            }
            if !ctx.viewport(|v| v.ime_owns_keys || v.ime_composing)
                && ctx.input(|i| i.key_pressed(egui::Key::Escape))
            {
                *active_drawer = None;
                self.drawer_warmup_frames = 0;
            }
            // 等 Win32 视口与 egui screen_rect 同步扩至 360x470 并稳定一帧后再挂载 Area，杜绝 SizingPass 锁死裁剪
            *peek_animating = true;
            ctx.request_repaint();
        } else if let Some(drawer) = active_drawer.filter(|_| !edge_carry_active) {
            let stage_w = if stage_w.is_finite() {
                stage_w.max(1.0)
            } else {
                COMPACT_STAGE_W
            };
            let stage_h = if stage_h.is_finite() {
                stage_h.max(1.0)
            } else {
                COMPACT_STAGE_H
            };
            let narrow_canvas = is_narrow || stage_w <= COMPACT_STAGE_W + 20.0;
            let fixed_nest = drawer == ActiveDrawer::Bed;
            let stage_zoom = if cfg!(windows) && settings.stage_scale.is_finite() {
                settings.stage_scale.max(0.25)
            } else {
                1.0
            };
            let d_s = if fixed_nest {
                NEST_CONTENT_SCALE / stage_zoom
            } else if narrow_canvas {
                ui_s.min(1.06)
            } else {
                ui_s.min(1.30)
            };
            let margin_edge = if fixed_nest { 4.0 / stage_zoom } else { 6.0 };
            let card_w = if fixed_nest {
                (NEST_DRAWER_SIZE.x / stage_zoom).min((stage_w - 2.0 * margin_edge).max(1.0))
            } else if narrow_canvas {
                (336.0 * d_s).min((stage_w - 12.0).max(1.0))
            } else {
                (326.0 * d_s).min((stage_w - 20.0).max(1.0))
            };
            let anchor_x = if narrow_canvas {
                stage_w * 0.5
            } else {
                cat_win_x
            };
            let center_x = safe_clamp_f32(
                anchor_x,
                card_w * 0.5 + margin_edge,
                stage_w - card_w * 0.5 - margin_edge,
            );
            let (pivot, anchor_pos, max_card_h, constrain_rect) = if fixed_nest {
                let nest_height = nest_drawer_height(settings.pet_display_mode());
                let height = (nest_height / stage_zoom).min((stage_h - 2.0 * margin_edge).max(1.0));
                let gap = 6.0 / stage_zoom;
                let preferred_top = if let Some(desk) = office_scene {
                    let above = visible_cat_rect.top() - gap - height;
                    let below = desk.keyboard.bottom().max(desk.mouse.bottom()) + gap;
                    if above >= margin_edge || below + height > stage_h - margin_edge {
                        above
                    } else {
                        below
                    }
                } else {
                    drawer_anchor_bar.map_or(margin_edge, |bar| {
                        let above_with_pet_exposed = bar.top() - 30.0 / stage_zoom - height;
                        let above = bar.top() - gap - height;
                        if docked.is_none() && above_with_pet_exposed >= margin_edge {
                            above_with_pet_exposed
                        } else if above >= margin_edge {
                            above
                        } else {
                            bar.bottom() + gap
                        }
                    })
                };
                let top = safe_clamp_f32(preferred_top, margin_edge, stage_h - margin_edge - height);
                (
                    egui::Align2::CENTER_TOP,
                    Pos2::new(center_x, top),
                    height,
                    Rect::from_min_size(Pos2::ZERO, Vec2::new(stage_w, stage_h)),
                )
            } else if let Some(bar) = drawer_anchor_bar {
                let avail_above = (bar.min.y - 8.0 - margin_edge).max(0.0);
                let avail_below = (stage_h - margin_edge - (bar.max.y + 8.0)).max(0.0);
                if avail_above >= avail_below {
                    let bottom_gap = if docked.is_none() && (bar.min.y - 54.0 - margin_edge) >= 352.0
                    {
                        54.0
                    } else {
                        8.0
                    };
                    let bottom_y = safe_clamp_f32(
                        bar.min.y - bottom_gap,
                        margin_edge + 160.0,
                        stage_h - margin_edge,
                    );
                    let max_h = safe_clamp_f32(
                        bottom_y - margin_edge,
                        160.0,
                        stage_h - margin_edge * 2.0,
                    );
                    let c_rect = Rect::from_min_max(
                        Pos2::new(0.0, margin_edge),
                        Pos2::new(stage_w, (bar.min.y - 8.0).max(margin_edge + 160.0)),
                    );
                    (
                        egui::Align2::CENTER_BOTTOM,
                        Pos2::new(center_x, bottom_y),
                        max_h,
                        c_rect,
                    )
                } else {
                    let top_y = safe_clamp_f32(
                        bar.max.y + 8.0,
                        margin_edge,
                        stage_h - margin_edge - 160.0,
                    );
                    let max_h = safe_clamp_f32(
                        stage_h - margin_edge - top_y,
                        160.0,
                        stage_h - margin_edge * 2.0,
                    );
                    let c_rect = Rect::from_min_max(
                        Pos2::new(0.0, top_y),
                        Pos2::new(stage_w, (stage_h - margin_edge).max(top_y + 1.0)),
                    );
                    (
                        egui::Align2::CENTER_TOP,
                        Pos2::new(center_x, top_y),
                        max_h,
                        c_rect,
                    )
                }
            } else {
                let top_y = 8.0;
                let max_h = safe_clamp_f32(
                    stage_h - top_y - margin_edge,
                    160.0,
                    stage_h - margin_edge * 2.0,
                );
                (
                    egui::Align2::CENTER_TOP,
                    Pos2::new(center_x, top_y),
                    max_h,
                    Rect::from_min_size(Pos2::ZERO, Vec2::new(stage_w, stage_h)),
                )
            };
            let pad_x = ((if fixed_nest { 14.0 } else { 10.0 }) * d_s).round() as i8;
            let pad_y = (7.0 * d_s).round() as i8;
            let inner_height = max_card_h - 2.0 * f32::from(pad_y);
            let max_scroll_h = (inner_height - 6.0).max(140.0);

            if self.last_drawer_open != Some(drawer) {
                self.last_drawer_open = Some(drawer);
                self.drawer_spring_t = 0.0;
                self.drawer_spring_vel = 0.0;
            }
            if step_spring_1d(
                &mut self.drawer_spring_t,
                &mut self.drawer_spring_vel,
                1.0,
                dt_anim,
                SpringPreset::PANEL_OPEN,
                0.005,
                settings.paw_reduce_motion,
            ) {
                *peek_animating = true;
                ctx.request_repaint();
            }
            let drawer_dir = if pivot == egui::Align2::CENTER_BOTTOM {
                4.2 * d_s
            } else {
                -4.2 * d_s
            };
            let spring_anchor =
                anchor_pos + Vec2::new(0.0, drawer_dir * (1.0 - self.drawer_spring_t));

            set_active_drawer_scale(ctx, d_s);
            let mut close_drawer = false;
            let area_resp = egui::Area::new(Id::new(("jinbao_prop_drawer", drawer as u8)))
                .order(Order::Foreground)
                .pivot(pivot)
                .fixed_pos(spring_anchor)
                .default_size(Vec2::new(card_w, max_card_h))
                .constrain_to(constrain_rect)
                .fade_in(false)
                .show(ctx, |ui| {
                    apply_base_text_styles(ui.style_mut(), d_s);
                    {
                        let vis = ui.visuals_mut();
                        vis.dark_mode = skin.is_dark;
                        vis.extreme_bg_color = skin.segmented_well;
                        vis.override_text_color = Some(skin.text_primary);
                        vis.widgets.inactive.bg_fill = skin.segmented_well;
                        vis.widgets.inactive.weak_bg_fill = skin.segmented_well;
                        vis.widgets.inactive.bg_stroke =
                            Stroke::new(0.85 * d_s, skin.stage_border);
                        vis.widgets.hovered.bg_fill = skin.hover_fill;
                        vis.widgets.hovered.bg_stroke = Stroke::new(1.0 * d_s, skin.caramel);
                        vis.widgets.active.bg_fill = skin.selected_pill;
                        vis.widgets.active.bg_stroke = Stroke::new(1.2 * d_s, skin.caramel);
                        vis.selection.bg_fill = skin.selection_fill;
                        vis.selection.stroke = Stroke::new(1.0_f32, skin.caramel);
                    }
                    ui.spacing_mut().item_spacing = Vec2::new(4.5 * d_s, 2.5 * d_s);
                    ui.spacing_mut().button_padding = Vec2::new(7.5 * d_s, 3.5 * d_s);
                    if fixed_nest {
                        ui.set_clip_rect(constrain_rect);
                        ui.spacing_mut().interact_size *= d_s;
                    }
                    ui.set_width(card_w);
                    ui.set_max_height(max_card_h);
                    let bg_painter = ui.painter().clone();
                    let shadow_slot = reserve_card_shadow(&bg_painter);
                    let surface_slot = bg_painter.add(egui::Shape::Noop);
                    let c_rad = 17.0 * d_s;
                    let frame = egui::Frame::NONE
                        .fill(Color32::TRANSPARENT)
                        .stroke(Stroke::NONE)
                        .corner_radius(c_rad)
                        .inner_margin(egui::Margin::symmetric(pad_x, pad_y));

                    let inner = frame.show(ui, |ui| {
                        if fixed_nest {
                            ui.set_width(card_w - 2.0 * f32::from(pad_x));
                            ui.set_height(inner_height);
                        } else {
                            ui.set_max_height(max_scroll_h + 2.0 * f32::from(pad_y));
                        }
                        paint_desktop_panel_decor(
                            ui.painter(),
                            ui.max_rect().expand2(Vec2::new(pad_x as f32, pad_y as f32)),
                            c_rad,
                            1.0,
                            skin,
                            d_s,
                        );
                        let paw_style = PawCushionStyle::from_preset(
                            settings.paw_preset,
                            settings.paw_custom_color,
                        );
                        if fixed_nest {
                            render_bed_drawer(
                                ui,
                                settings,
                                &paw_style,
                                stage.behavior.current,
                                stage.behavior.active_sitting_action,
                                commands,
                                &mut close_drawer,
                            );
                        } else {
                            egui::ScrollArea::vertical()
                                .id_salt(("peeko_drawer_outer_scroll", drawer as u8))
                                .max_height(max_scroll_h)
                                .auto_shrink([false, true])
                                .show(ui, |ui| {
                                    if drawer == ActiveDrawer::Bowl {
                                        render_bowl_drawer(
                                            ui,
                                            now,
                                            settings,
                                            daily,
                                            weather,
                                            commands,
                                            &mut close_drawer,
                                        );
                                    } else {
                                        *editing_text |= render_yarn_drawer(
                                            ui,
                                            now,
                                            settings,
                                            daily,
                                            clip_svc,
                                            mail_snap,
                                            &mut self.yarn_subtab,
                                            &mut self.todo_draft,
                                            &mut self.todo_repeat_daily,
                                            &mut self.clip_search,
                                            commands,
                                            &mut close_drawer,
                                        );
                                    }
                                });
                        }
                    });
                    let drawer_box = inner.response.rect;
                    bg_painter.set(
                        surface_slot,
                        egui::Shape::Vec(build_live_liquid_glass_shell_shapes(
                            ctx,
                            drawer_box,
                            c_rad,
                            skin,
                            d_s,
                            1.0,
                        )),
                    );
                    commit_card_shadow(&bg_painter, shadow_slot, drawer_box, c_rad);
                });
            set_active_drawer_scale(ctx, 1.0);

            let drawer_rect = area_resp.response.rect;
            let hit_padding = if fixed_nest { 1.5 / stage_zoom } else { 2.0 };
            ui_rects_px.push(rect_to_px(drawer_rect.expand(hit_padding), ppp));

            // 点击抽屉外部空白或按 Esc 时温和收起；避开底部胶囊与道具热区避免按下关闭、松手又重开
            let ime_active = ctx.viewport(|v| v.ime_owns_keys || v.ime_composing);
            if close_drawer || (!ime_active && ctx.input(|i| i.key_pressed(egui::Key::Escape))) {
                *active_drawer = None;
                self.dismiss_press_latch = false;
            } else if !ime_active && pointer_pressed && !over_dock_or_prop {
                if let Some(cpos) = cursor_in_window {
                    if !drawer_rect.expand(8.0).contains(cpos) {
                        *active_drawer = None;
                        self.dismiss_press_latch = true;
                    }
                }
            }
        }
    }
}

// ==================== 三大道具温馨弹出抽屉 ====================

/// 先测量摆放右侧按钮，再在剩余左侧空间截断渲染文本，杜绝窄屏或大字号缩放下横行碰撞重叠。
pub(super) fn split_row_right_first(
    ui: &mut egui::Ui,
    min_h: f32,
    add_left: impl FnOnce(&mut egui::Ui),
    add_right: impl FnOnce(&mut egui::Ui),
) {
    let w = ui.available_width().max(40.0);
    ui.allocate_ui_with_layout(
        Vec2::new(w, min_h),
        egui::Layout::right_to_left(egui::Align::Center),
        |ui| {
            add_right(ui);
            let rem_w = ui.available_width().max(24.0);
            ui.allocate_ui_with_layout(
                Vec2::new(rem_w, min_h),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.set_max_width(rem_w);
                    add_left(ui);
                },
            );
        },
    );
}

/// 桌宠互动高对比磨砂动作磁贴：深浅壁纸下均具轻盈边框质感，激活态升起实体胶囊并点亮焦糖微光锚点。
fn nest_action_tile_btn(
    ui: &mut egui::Ui,
    label: &str,
    selected: bool,
    size: Vec2,
    skin: &DesktopSkinPalette,
    s: f32,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::Button, ui.is_enabled(), selected, label)
    });
    if ui.is_rect_visible(rect) {
        let pressed = response.is_pointer_button_down_on();
        let hovered = response.hovered();
        let draw_r = if pressed { rect.shrink(0.45 * s) } else { rect };
        let radius = 8.8 * s;
        let painter = ui.painter();

        let fill = if selected {
            skin.selected_pill
        } else if pressed {
            crate::ui::theme::mix_rgb(skin.neutral_chip_hover, skin.text_primary, 0.08)
        } else if hovered {
            skin.neutral_chip_hover
        } else {
            skin.stage_card
        };

        if selected && !pressed {
            painter.rect_filled(
                draw_r.translate(Vec2::new(0.0, 1.0 * s)),
                radius,
                skin.selected_pill_shadow,
            );
        }

        painter.rect_filled(draw_r, radius, fill);

        if response.has_focus() || selected {
            let active_border =
                crate::ui::theme::mix_rgb(skin.selected_pill_border, skin.caramel, 0.45);
            painter.rect_stroke(
                draw_r,
                radius,
                Stroke::new((1.05 * s).max(1.0), active_border),
                StrokeKind::Inside,
            );
        } else if hovered {
            let hover_border = crate::ui::theme::mix_rgb(skin.stage_border, skin.caramel, 0.38);
            painter.rect_stroke(
                draw_r,
                radius,
                Stroke::new((0.95 * s).max(0.9), hover_border),
                StrokeKind::Inside,
            );
        } else {
            painter.rect_stroke(
                draw_r,
                radius,
                Stroke::new((0.85 * s).max(0.85), skin.stage_border),
                StrokeKind::Inside,
            );
        }

        let raw_ink = if selected || hovered {
            skin.text_primary
        } else {
            skin.text_secondary
        };
        let text = ensure_contrast_over(raw_ink, fill, 4.6);
        let weight = if selected {
            Weight::Medium
        } else {
            Weight::Regular
        };
        let galley = painter.layout_no_wrap(
            label.to_string(),
            tfont_w(Surface::Stage, TypeRole::Callout, weight, s),
            text,
        );
        paint_crisp_galley(
            painter,
            draw_r.center() - galley.mesh_bounds.center().to_vec2(),
            galley,
            text,
        );

        if selected {
            let dot_pos = Pos2::new(draw_r.right() - 5.2 * s, draw_r.top() + 5.2 * s);
            painter.circle_filled(
                dot_pos,
                3.1 * s,
                Color32::from_rgba_unmultiplied(
                    skin.caramel.r(),
                    skin.caramel.g(),
                    skin.caramel.b(),
                    68,
                ),
            );
            painter.circle_filled(dot_pos, 1.75 * s, skin.caramel);
        }
    }
    response.on_hover_cursor(CursorIcon::PointingHand)
}

/// 桌宠互动分区眉题：左侧焦糖微圆点 + 清晰中号字重标题 + 右侧柔和渐隐细线，利落分明。
fn nest_section_eyebrow(ui: &mut egui::Ui, title: &str, skin: &DesktopSkinPalette, s: f32) {
    let w = ui.available_width().max(40.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, 14.5 * s), Sense::hover());
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let dot_center = Pos2::new(rect.left() + 3.2 * s, rect.center().y);
        painter.circle_filled(dot_center, 2.2 * s, skin.caramel);
        let g = painter.layout_no_wrap(
            title.to_string(),
            tfont(Surface::Stage, TypeRole::Caption, s),
            skin.text_secondary,
        );
        let label_x = rect.left() + 8.5 * s;
        paint_crisp_galley(
            painter,
            Pos2::new(label_x, rect.center().y - g.size().y * 0.5),
            g.clone(),
            skin.text_secondary,
        );
        let line_x0 = label_x + g.size().x + 7.5 * s;
        let line_x1 = rect.right() - 2.0 * s;
        if line_x1 > line_x0 + 8.0 * s {
            paint_liquid_hairline(painter, line_x0, line_x1, rect.center().y, skin, s);
        }
    }
}

/// 抽屉内轻量微胶囊按钮（全面替代简陋的 `ui.small_button`）。
fn drawer_micro_btn(
    ui: &mut egui::Ui,
    label: &str,
    danger: bool,
    skin: &DesktopSkinPalette,
    s: f32,
) -> egui::Response {
    let fg = if danger {
        skin.coral
    } else {
        skin.text_secondary
    };
    let g = ui
        .painter()
        .layout_no_wrap(label.to_string(), tfont(Surface::Stage, TypeRole::Caption, s), fg);
    let h = 20.5 * s;
    let w = (g.size().x + 11.0 * s).max(20.5 * s);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, h), Sense::click());
    if ui.is_rect_visible(rect) {
        let hov = resp.hovered();
        let fill = if hov {
            if danger {
                skin.coral_soft
            } else {
                skin.neutral_chip_hover
            }
        } else {
            skin.neutral_chip
        };
        ui.painter().rect_filled(rect, h * 0.5, fill);
        if hov && danger {
            ui.painter().rect_stroke(
                rect,
                h * 0.5,
                Stroke::new(
                    (1.0 * s).max(1.0),
                    crate::ui::theme::mix_rgb(skin.coral_soft, skin.coral, 0.45),
                ),
                StrokeKind::Inside,
            );
        }
        let ink = if hov && !danger {
            skin.text_primary
        } else {
            fg
        };
        paint_crisp_galley(ui.painter(), rect.center() - g.size() * 0.5, g, ink);
    }
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

/// 抽屉内圆角勾选圆点（替代原生方框 `ui.checkbox`）。
fn drawer_check_circle(
    ui: &mut egui::Ui,
    checked: &mut bool,
    skin: &DesktopSkinPalette,
    s: f32,
) -> bool {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(18.0 * s), Sense::click());
    let mut toggled = false;
    if resp.clicked() {
        *checked = !*checked;
        toggled = true;
    }
    if ui.is_rect_visible(rect) {
        let r = 7.2 * s;
        let c = rect.center();
        if *checked {
            ui.painter().circle_filled(c, r, skin.sage);
            let st = Stroke::new(1.5 * s, Color32::WHITE);
            ui.painter().line_segment(
                [
                    c + Vec2::new(-3.0 * s, 0.2 * s),
                    c + Vec2::new(-0.8 * s, 2.4 * s),
                ],
                st,
            );
            ui.painter().line_segment(
                [
                    c + Vec2::new(-0.8 * s, 2.4 * s),
                    c + Vec2::new(3.2 * s, -2.2 * s),
                ],
                st,
            );
        } else {
            ui.painter().circle_filled(c, r, skin.stage_card);
            ui.painter().circle_stroke(
                c,
                r,
                Stroke::new(
                    1.1 * s,
                    if resp.hovered() {
                        skin.caramel
                    } else {
                        skin.text_muted
                    },
                ),
            );
        }
    }
    resp.on_hover_cursor(CursorIcon::PointingHand);
    toggled
}

fn render_bed_drawer(
    ui: &mut egui::Ui,
    settings: &Settings,
    paw_style: &PawCushionStyle,
    current_act: Activity,
    active_sitting: Option<SittingAction>,
    commands: &mut Vec<StageCommand>,
    close_drawer: &mut bool,
) {
    let display_mode = settings.pet_display_mode();
    let s = active_drawer_scale(ui.ctx());
    let skin = active_desktop_skin(ui.ctx());
    drawer_header(
        ui,
        "桌宠互动",
        paw_style,
        true,
        settings.paw_reduce_motion,
        StageCommand::OpenSettings(Some(0)),
        None,
        false,
        commands,
        close_drawer,
    );
    ui.spacing_mut().item_spacing.y = 4.5 * s;

    // 1. 顶部全局模式一体式凹槽悬浮胶囊滑轨（与下方动作磁贴彻底分层，零原生悬浮框）
    let full_w = ui.available_width();
    let track_pad = 2.5 * s;
    let mode_gap = 3.0 * s;
    let track_h = 28.5 * s;
    let (track_rect, _) = ui.allocate_exact_size(Vec2::new(full_w, track_h), Sense::hover());
    if ui.is_rect_visible(track_rect) {
        ui.painter()
            .rect_filled(track_rect, 9.5 * s, skin.segmented_well);
        ui.painter().rect_stroke(
            track_rect,
            9.5 * s,
            Stroke::new((0.95 * s).max(0.85), skin.stage_border),
            StrokeKind::Inside,
        );
    }
    let inner_track = track_rect.shrink(track_pad);
    let seg_w = ((inner_track.width() - 3.0 * mode_gap) / 4.0).max(24.0 * s);
    for (idx, mode) in PetDisplayMode::ALL.into_iter().enumerate() {
        let x0 = inner_track.left() + idx as f32 * (seg_w + mode_gap);
        let seg_r = Rect::from_min_size(
            Pos2::new(x0, inner_track.top()),
            Vec2::new(seg_w, inner_track.height()),
        );
        let resp = ui.interact(seg_r, ui.id().with(("nest_mode_seg", idx)), Sense::click());
        let active = display_mode == mode;
        resp.widget_info(|| {
            egui::WidgetInfo::selected(
                egui::WidgetType::Button,
                ui.is_enabled(),
                active,
                mode.label(),
            )
        });
        if ui.is_rect_visible(seg_r) {
            let painter = ui.painter();
            if active {
                let active_border =
                    crate::ui::theme::mix_rgb(skin.selected_pill_border, skin.caramel, 0.35);
                painter.rect_filled(
                    seg_r.translate(Vec2::new(0.0, 0.9 * s)),
                    7.2 * s,
                    skin.selected_pill_shadow,
                );
                painter.rect_filled(seg_r, 7.2 * s, skin.selected_pill);
                painter.rect_stroke(
                    seg_r,
                    7.2 * s,
                    Stroke::new((1.05 * s).max(1.0), active_border),
                    StrokeKind::Inside,
                );
            } else if resp.hovered() {
                painter.rect_filled(seg_r, 7.2 * s, skin.hover_fill);
                painter.rect_stroke(
                    seg_r,
                    7.2 * s,
                    Stroke::new(
                        (0.8 * s).max(0.8),
                        Color32::from_rgba_unmultiplied(
                            skin.stage_border.r(),
                            skin.stage_border.g(),
                            skin.stage_border.b(),
                            150,
                        ),
                    ),
                    StrokeKind::Inside,
                );
            }
            let raw_ink = if active || resp.hovered() {
                skin.text_primary
            } else {
                skin.text_secondary
            };
            let bg_ref = if active {
                skin.selected_pill
            } else if resp.hovered() {
                skin.hover_fill
            } else {
                skin.segmented_well
            };
            let fg = ensure_contrast_over(raw_ink, bg_ref, 4.6);
            let g = painter.layout_no_wrap(
                mode.label().to_string(),
                tfont_w(
                    Surface::Stage,
                    TypeRole::Callout,
                    if active {
                        Weight::Medium
                    } else {
                        Weight::Regular
                    },
                    s,
                ),
                fg,
            );
            paint_crisp_galley(
                painter,
                seg_r.center() - g.mesh_bounds.center().to_vec2(),
                g,
                fg,
            );
        }
        if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() && !active {
            commands.push(StageCommand::SetPetDisplayMode(mode));
            *close_drawer = matches!(mode, PetDisplayMode::Hidden | PetDisplayMode::Docked);
        }
    }

    let gap = 5.5 * s;
    match display_mode {
        PetDisplayMode::Daily => {
            // 2. 互动动作 (3×4) 与 端坐小动作 (1×4) 高对比磨砂磁贴网格
            let first_actions = [
                Activity::Play,
                Activity::Roll,
                Activity::Stroll,
                Activity::Drink,
            ];
            let mut daily_items: Vec<(&'static str, bool, StageCommand)> = Vec::with_capacity(12);
            let other_actions = Activity::ALL
                .into_iter()
                .filter(|act| !first_actions.contains(act));
            for act in first_actions.into_iter().chain(other_actions) {
                let selected = current_act == act && active_sitting.is_none();
                daily_items.push((
                    act.short_label(),
                    selected,
                    StageCommand::RequestActivity(act),
                ));
            }
            daily_items.push(("舔爪洗脸", false, StageCommand::RequestGroom));
            daily_items.push(("伸个懒腰", false, StageCommand::TriggerCatStretchOnly));
            daily_items.push(("睡醒散步", false, StageCommand::RequestWakeStrollShowcase));

            let sitting_items = SittingAction::INTERACTIVE_MENU.map(|action| {
                (
                    action.short_label(),
                    active_sitting == Some(action),
                    StageCommand::RequestSittingAction(action),
                )
            });

            let tile_width = (full_w - 3.0 * gap) / 4.0;
            let tile_size = Vec2::new(tile_width, 26.2 * s);
            let mut section = |ui: &mut egui::Ui, title: &str, items: &[(&str, bool, StageCommand)]| {
                nest_section_eyebrow(ui, title, &skin, s);
                for row in items.chunks(4) {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = gap;
                        for (label, selected, command) in row {
                            if nest_action_tile_btn(ui, label, *selected, tile_size, &skin, s).clicked() {
                                commands.push(command.clone());
                                *close_drawer = true;
                            }
                        }
                    });
                }
            };

            section(ui, "互动动作", &daily_items);
            ui.add_space(1.5 * s);
            section(ui, "端坐小动作", &sitting_items);
        }
        PetDisplayMode::Office => {
            let tile_h = 26.2 * s;
            let office_actions = [
                (
                    "抬眼看看",
                    active_sitting == Some(SittingAction::Blink),
                    StageCommand::RequestSittingAction(SittingAction::Blink),
                ),
                (
                    "抬爪打招呼",
                    active_sitting == Some(SittingAction::RaisePaw),
                    StageCommand::RequestSittingAction(SittingAction::RaisePaw),
                ),
                ("伸个懒腰", false, StageCommand::TriggerCatStretchOnly),
            ];
            let tile_w_3 = (full_w - 2.0 * gap) / 3.0;
            nest_section_eyebrow(ui, "办公互动", &skin, s);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for (label, selected, command) in office_actions {
                    if nest_action_tile_btn(ui, label, selected, Vec2::new(tile_w_3, tile_h), &skin, s)
                        .clicked()
                    {
                        commands.push(command);
                        *close_drawer = true;
                    }
                }
            });

            ui.add_space(1.5 * s);
            let scale_pct = (settings.stage_scale * 100.0).round() as u32;
            let size_items = [
                ("小巧", scale_pct <= 85, StageCommand::SetStageScalePercent(80), false),
                (
                    "标准",
                    (86..=108).contains(&scale_pct),
                    StageCommand::SetStageScalePercent(100),
                    false,
                ),
                ("大只", scale_pct >= 109, StageCommand::SetStageScalePercent(115), false),
                (
                    "回日常",
                    false,
                    StageCommand::SetPetDisplayMode(PetDisplayMode::Daily),
                    false,
                ),
            ];
            let tile_w_4 = (full_w - 3.0 * gap) / 4.0;
            nest_section_eyebrow(ui, "桌宠体型", &skin, s);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for (label, selected, command, should_close) in size_items {
                    if nest_action_tile_btn(ui, label, selected, Vec2::new(tile_w_4, tile_h), &skin, s)
                        .clicked()
                    {
                        commands.push(command);
                        if should_close {
                            *close_drawer = true;
                        }
                    }
                }
            });
        }
        PetDisplayMode::Docked => {
            ui.spacing_mut().item_spacing.y = 3.2 * s;
            let tile_h = 24.0 * s;
            let dock_items = [
                (
                    "贴左侧",
                    settings.edge_dock == Some(EdgeDock::Left),
                    StageCommand::SetEdgeDock(Some(EdgeDock::Left)),
                ),
                (
                    "贴右侧",
                    settings.edge_dock == Some(EdgeDock::Right),
                    StageCommand::SetEdgeDock(Some(EdgeDock::Right)),
                ),
                (
                    "贴底部",
                    settings.edge_dock == Some(EdgeDock::Bottom),
                    StageCommand::SetEdgeDock(Some(EdgeDock::Bottom)),
                ),
            ];
            let tile_w_3 = (full_w - 2.0 * gap) / 3.0;
            nest_section_eyebrow(ui, "贴边位置", &skin, s);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for (label, selected, command) in dock_items {
                    if nest_action_tile_btn(ui, label, selected, Vec2::new(tile_w_3, tile_h), &skin, s)
                        .clicked()
                    {
                        commands.push(command);
                        *close_drawer = true;
                    }
                }
            });

            let switch_items = [
                (
                    "唤回桌面日常",
                    StageCommand::SetPetDisplayMode(PetDisplayMode::Daily),
                ),
                (
                    "切到办公陪打字",
                    StageCommand::SetPetDisplayMode(PetDisplayMode::Office),
                ),
            ];
            let tile_w_2 = (full_w - gap) / 2.0;
            nest_section_eyebrow(ui, "快速切换", &skin, s);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for (label, command) in switch_items {
                    if nest_action_tile_btn(ui, label, false, Vec2::new(tile_w_2, tile_h), &skin, s)
                        .clicked()
                    {
                        commands.push(command);
                        *close_drawer = true;
                    }
                }
            });
        }
        PetDisplayMode::Hidden => {
            let (cap_rect, _) = ui.allocate_exact_size(Vec2::new(full_w, 18.0 * s), Sense::hover());
            if ui.is_rect_visible(cap_rect) {
                let caption = ui.painter().layout_no_wrap(
                    "桌宠休息中 · 百宝袋仍在陪伴".to_string(),
                    tfont(Surface::Stage, TypeRole::Footnote, s),
                    skin.text_secondary,
                );
                paint_crisp_galley(
                    ui.painter(),
                    cap_rect.center() - caption.mesh_bounds.center().to_vec2(),
                    caption,
                    skin.text_secondary,
                );
            }
            if nest_action_tile_btn(
                ui,
                "唤回桌面陪伴",
                true,
                Vec2::new(full_w, 28.0 * s),
                &skin,
                s,
            )
            .clicked()
            {
                commands.push(StageCommand::SetPetDisplayMode(PetDisplayMode::Daily));
                *close_drawer = true;
            }
        }
    }
}

fn render_bowl_drawer(
    ui: &mut egui::Ui,
    now: DateTime<Local>,
    settings: &Settings,
    daily: &DailyState,
    weather: &WeatherPairSnapshot,
    commands: &mut Vec<StageCommand>,
    close_drawer: &mut bool,
) {
    let s = active_drawer_scale(ui.ctx());
    let skin = active_desktop_skin(ui.ctx());
    let on_sapphire = ensure_contrast_over(skin.on_accent, skin.sapphire, 4.5);
    let paw_style = PawCushionStyle::from_preset(settings.paw_preset, settings.paw_custom_color);
    drawer_header(
        ui,
        "猫碗与水杯 · 饮水与养宠管家",
        &paw_style,
        false,
        settings.paw_reduce_motion,
        StageCommand::OpenSettingsSection(crate::ui::settings_view::SettingsSection::PetCare),
        Some("管家设置"),
        true,
        commands,
        close_drawer,
    );

    // 1. 饮水打卡区
    egui::Frame::NONE
        .fill(skin.sapphire_soft)
        .stroke(Stroke::new(
            0.8 * s,
            Color32::from_rgba_unmultiplied(
                skin.sapphire.r(),
                skin.sapphire.g(),
                skin.sapphire.b(),
                74,
            ),
        ))
        .corner_radius(11.0 * s)
        .inner_margin(egui::Margin::symmetric(
            (10.0 * s).round() as i8,
            (8.0 * s).round() as i8,
        ))
        .show(ui, |ui| {
            let f_w_main = tfont(Surface::Stage, TypeRole::Headline, s);
            let f_w_sub = tfont(Surface::Stage, TypeRole::Footnote, s);
            let ml = daily.water_cups * settings.water_cup_ml;
            split_row_right_first(
                ui,
                36.0 * s,
                |ui| {
                    ui.vertical(|ui| {
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(format!(
                                    "今日饮水 {}/{} 杯（{} ml）",
                                    daily.water_cups, settings.water_goal_cups, ml
                                ))
                                .font(f_w_main)
                                .color(skin.text_primary),
                            )
                            .truncate(),
                        );
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(format!(
                                    "每 {} 分钟温和提醒一次",
                                    settings.water_interval_mins
                                ))
                                .font(f_w_sub)
                                .color(skin.text_secondary),
                            )
                            .truncate(),
                        );
                    });
                },
                |ui| {
                    if pill_action_button(
                        ui,
                        &format!("+ 喝一杯 ({}ml)", settings.water_cup_ml),
                        skin.sapphire,
                        on_sapphire,
                    )
                    .clicked()
                    {
                        commands.push(StageCommand::DrinkWater);
                        *close_drawer = true;
                    }
                },
            );
        });

    ui.add_space(6.0 * s);

    // 2. 双城天气守望（公司 + 家里进宝所在城市）
    if settings.weather_enabled {
        let f_wea = tfont(Surface::Stage, TypeRole::Callout, s);
        let f_wea_home = tfont_w(Surface::Stage, TypeRole::Callout, Weight::Medium, s);
        ui.horizontal_wrapped(|ui| {
            let office_txt = weather
                .office
                .as_ref()
                .map(|w| format!("办公：{}", w.summary()))
                .unwrap_or_else(|| "办公天气加载中…".into());
            ui.label(
                egui::RichText::new(office_txt)
                    .font(f_wea)
                    .color(skin.text_primary),
            );
            if let Some(home) = &weather.home {
                ui.label(
                    egui::RichText::new(format!("· 家里：{}", home.summary()))
                        .font(f_wea_home)
                        .color(skin.caramel),
                );
            }
        });
        ui.add_space(4.0 * s);
    }

    // 3. 铲屎官周期护理与口粮余量
    let today = now.date_naive();
    let (rem_g, rem_days) = settings.food.remaining_grams_and_days(today);
    let food_low = settings.food.needs_restock(today);

    egui::Frame::NONE
        .fill(if food_low {
            skin.coral_soft
        } else {
            skin.stage_card
        })
        .stroke(Stroke::new(
            0.8 * s,
            if food_low {
                Color32::from_rgba_unmultiplied(skin.coral.r(), skin.coral.g(), skin.coral.b(), 86)
            } else {
                skin.stage_border
            },
        ))
        .corner_radius(11.0 * s)
        .inner_margin(egui::Margin::symmetric(
            (10.0 * s).round() as i8,
            (7.0 * s).round() as i8,
        ))
        .show(ui, |ui| {
            let f_food = tfont_w(Surface::Stage, TypeRole::Body, Weight::Medium, s);
            let food_text = format!(
                "{}：约剩 {}g（够吃 {} 天）",
                settings.food.brand_note, rem_g, rem_days
            );
            split_row_right_first(
                ui,
                25.0 * s,
                |ui| {
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(&food_text)
                                .font(f_food)
                                .color(if food_low {
                                    skin.coral
                                } else {
                                    skin.text_primary
                                }),
                        )
                        .truncate(),
                    );
                },
                |ui| {
                    if chip_button(ui, "拆新粮重置", false).clicked() {
                        commands.push(StageCommand::ResetFoodBag);
                    }
                },
            );
        });

    ui.add_space(5.0 * s);
    let f_care_hdr = tfont_w(Surface::Stage, TypeRole::Callout, Weight::Medium, s);
    ui.label(
        egui::RichText::new(format!("{} 的近期护理备忘：", settings.profile.name))
            .font(f_care_hdr)
            .color(skin.text_secondary),
    );
    ui.add_space(2.0 * s);

    egui::ScrollArea::vertical()
        .id_salt("bowl_care_scroll")
        .max_height(114.0 * s)
        .show(ui, |ui| {
            let f_task = tfont(Surface::Stage, TypeRole::Body, s);
            let f_tag = tfont(Surface::Stage, TypeRole::Caption, s);
            let mut sorted: Vec<_> = settings.care_tasks.iter().filter(|t| t.enabled).collect();
            sorted.sort_by_key(|t| t.days_remaining(today));
            for task in sorted.into_iter().take(4) {
                let rem = task.days_remaining(today);
                let due = rem <= 2;
                let tag = if rem < 0 {
                    format!("已超期 {} 天", -rem)
                } else if rem == 0 {
                    "今天到期".into()
                } else {
                    format!("余 {} 天", rem)
                };
                split_row_right_first(
                    ui,
                    25.0 * s,
                    |ui| {
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(&task.title)
                                    .font(f_task.clone())
                                    .color(skin.text_primary),
                            )
                            .truncate(),
                        );
                    },
                    |ui| {
                        ui.spacing_mut().item_spacing.x = 5.0 * s;
                        if chip_button(ui, "已做 ✓", false).clicked() {
                            commands.push(StageCommand::MarkCareDone(task.id.clone()));
                        }
                        ui.label(
                            egui::RichText::new(format!("({tag})"))
                                .font(f_tag.clone())
                                .color(if due {
                                    skin.coral
                                } else {
                                    skin.text_secondary
                                }),
                        );
                    },
                );
            }
        });
}

#[allow(clippy::too_many_arguments)]
fn render_yarn_drawer(
    ui: &mut egui::Ui,
    now: DateTime<Local>,
    settings: &Settings,
    daily: &mut DailyState,
    clip_svc: &SafeClipboardService,
    mail_snap: &MailStatusSnapshot,
    yarn_subtab: &mut u8,
    todo_draft: &mut String,
    todo_repeat_daily: &mut bool,
    clip_search: &mut String,
    commands: &mut Vec<StageCommand>,
    close_drawer: &mut bool,
) -> bool {
    let s = active_drawer_scale(ui.ctx());
    let skin = active_desktop_skin(ui.ctx());
    let mut editing = false;
    use crate::ui::settings_view::SettingsSection;
    let (settings_section, settings_label) = match *yarn_subtab {
        1 => (SettingsSection::Clipboard, "剪贴板设置"),
        2 => (SettingsSection::Mail, "验证码设置"),
        _ => (SettingsSection::Shelf, "置物架设置"),
    };
    let paw_style = PawCushionStyle::from_preset(settings.paw_preset, settings.paw_custom_color);
    drawer_header(
        ui,
        "收纳 · 暂存 · 剪贴板 · 验证码",
        &paw_style,
        false,
        settings.paw_reduce_motion,
        StageCommand::OpenSettingsSection(settings_section),
        Some(settings_label),
        true,
        commands,
        close_drawer,
    );

    // 顶部三合一轻巧分页胶囊
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(5.0 * s, 4.0 * s);
        let clip_cnt = clip_svc.lock().items.len();
        let tabs = [
            (0u8, format!("文件与待办 ({})", daily.shelf_files.len())),
            (1u8, format!("安全剪贴板 ({clip_cnt})")),
            (2u8, format!("验证码 ({})", mail_snap.recent_otps.len())),
        ];
        for (idx, lbl) in tabs {
            if chip_button(ui, &lbl, *yarn_subtab == idx).clicked() {
                *yarn_subtab = idx;
            }
        }
    });
    ui.add_space(6.0 * s);

    if *yarn_subtab == 1 {
        let mut h = clip_svc.lock();
        let f_note = tfont(Surface::Stage, TypeRole::Callout, s);
        if !settings.safe_clipboard_enabled {
            ui.label(
                egui::RichText::new("安全剪贴板记录已关闭，可在「助手设置」中开启。")
                    .font(f_note)
                    .color(skin.text_secondary),
            );
        } else if h.items.is_empty() {
            egui::Frame::NONE
                .fill(skin.stage_card)
                .corner_radius(8.0 * s)
                .inner_margin(egui::Margin::symmetric(
                    (10.0 * s).round() as i8,
                    (8.0 * s).round() as i8,
                ))
                .show(ui, |ui| {
                    ui.label(
                        egui::RichText::new(
                            "复制文字或图片后会自动收纳在这里（自动过滤 1Password / Bitwarden 等密码管理器敏感项）~",
                        )
                        .font(f_note)
                        .color(skin.text_secondary),
                    );
                });
        } else {
            let has_clip_query = !clip_search.is_empty();
            let mut clear_clip_query = false;
            split_row_right_first(
                ui,
                25.0 * s,
                |ui| {
                    let sw = ui.available_width().max(80.0);
                    let search_resp = ui.add_sized(
                        [sw, 24.0 * s],
                        egui::TextEdit::singleline(clip_search).hint_text("搜索剪贴板关键词…"),
                    );
                    editing |= search_resp.has_focus()
                        || ui.ctx().viewport(|v| v.ime_owns_keys || v.ime_composing);
                },
                |ui| {
                    if drawer_micro_btn(ui, "清空未置顶", false, &skin, s).clicked() {
                        h.clear_recent();
                    }
                    if has_clip_query && drawer_micro_btn(ui, "清除", false, &skin, s).clicked() {
                        clear_clip_query = true;
                    }
                },
            );
            if clear_clip_query {
                clip_search.clear();
            }
            ui.add_space(4.0 * s);
            let q = clip_search.trim().to_lowercase();
            let mut pin_idx = None;
            let mut rm_idx = None;
            let mut copy_txt = None;
            let mut paste_txt = None;
            let f_clip = tfont(Surface::Stage, TypeRole::Body, s);
            egui::ScrollArea::vertical()
                .id_salt("yarn_clip_scroll")
                .max_height(182.0 * s)
                .show(ui, |ui| {
                    for (i, entry) in h.items.iter().enumerate() {
                        if !q.is_empty() && !entry.text.to_lowercase().contains(&q) {
                            continue;
                        }
                        let hover_id = Id::new(("yarn_clip_row_hov", i));
                        let row_hovered = ui
                            .ctx()
                            .data(|d| d.get_temp::<bool>(hover_id))
                            .unwrap_or(false);
                        let kind = classify_clip_text(&entry.text);
                        let lines = clip_line_count(&entry.text);
                        let preview = entry.image.map_or_else(
                            || preview_single_line(&entry.text, 24),
                            |image| format!("图片 {}×{}", image.width, image.height),
                        );
                        let row_scope = ui.scope(|ui| {
                            egui::Frame::NONE
                                .fill(if row_hovered {
                                    skin.hover_fill
                                } else {
                                    Color32::TRANSPARENT
                                })
                                .corner_radius(egui::CornerRadius::same((6.0 * s).round() as u8))
                                .inner_margin(egui::Margin::symmetric(4, 2))
                                .show(ui, |ui| {
                                    split_row_right_first(
                                        ui,
                                        22.0 * s,
                                        |ui| {
                                            ui.horizontal(|ui| {
                                                ui.spacing_mut().item_spacing.x = 4.0 * s;
                                                let tag = if entry.pinned {
                                                    "★"
                                                } else {
                                                    match kind {
                                                        ClipKind::Color(_, _, _) => "色",
                                                        ClipKind::Url { .. } => "链",
                                                        ClipKind::Code => "码",
                                                        ClipKind::Text => "·",
                                                    }
                                                };
                                                if let ClipKind::Color(r, g, b) = kind {
                                                    let sw_r = ui
                                                        .allocate_exact_size(
                                                            Vec2::splat(10.0 * s),
                                                            Sense::hover(),
                                                        )
                                                        .0;
                                                    ui.painter().rect_filled(
                                                        sw_r,
                                                        2.5 * s,
                                                        Color32::from_rgb(r, g, b),
                                                    );
                                                } else {
                                                    ui.label(
                                                        egui::RichText::new(tag)
                                                            .font(tfont(
                                                                Surface::Stage,
                                                                TypeRole::Caption,
                                                                s,
                                                            ))
                                                            .color(if entry.pinned {
                                                                skin.caramel
                                                            } else {
                                                                skin.sapphire
                                                            }),
                                                    );
                                                }
                                                let label_txt = if lines > 1 {
                                                    format!("{preview} +{lines}行")
                                                } else {
                                                    preview.clone()
                                                };
                                                let resp = ui
                                                    .add(
                                                        egui::Label::new(
                                                            egui::RichText::new(label_txt)
                                                                .font(f_clip.clone())
                                                                .color(if entry.pinned {
                                                                    skin.caramel
                                                                } else {
                                                                    skin.text_primary
                                                                }),
                                                        )
                                                        .truncate()
                                                        .sense(Sense::click()),
                                                    )
                                                    .on_hover_cursor(CursorIcon::PointingHand);
                                                if resp.clicked() {
                                                    copy_txt = Some(entry.clone());
                                                }
                                            });
                                        },
                                        |ui| {
                                            if row_hovered {
                                                if drawer_micro_btn(ui, "贴回", false, &skin, s)
                                                    .clicked()
                                                {
                                                    paste_txt = Some(entry.clone());
                                                }
                                                if drawer_micro_btn(
                                                    ui,
                                                    if entry.pinned { "取消" } else { "置顶" },
                                                    false,
                                                    &skin,
                                                    s,
                                                )
                                                .clicked()
                                                {
                                                    pin_idx = Some(i);
                                                }
                                                if drawer_micro_btn(ui, "×", true, &skin, s)
                                                    .clicked()
                                                {
                                                    rm_idx = Some(i);
                                                }
                                            } else {
                                                ui.label(
                                                    egui::RichText::new(&entry.at)
                                                        .font(tfont(
                                                            Surface::Stage,
                                                            TypeRole::Footnote,
                                                            s,
                                                        ))
                                                        .color(skin.text_secondary),
                                                );
                                            }
                                        },
                                    );
                                });
                        });
                        let next_hov = ui.rect_contains_pointer(row_scope.response.rect);
                        ui.ctx().data_mut(|d| d.insert_temp(hover_id, next_hov));
                    }
                });
            let paste = paste_txt.is_some();
            if let Some(entry) = paste_txt.or(copy_txt) {
                if let Some(image) = entry.image {
                    commands.push(StageCommand::RestoreClipboardImage { image, paste });
                } else if paste {
                    commands.push(StageCommand::PasteBackClipboard(entry.text));
                } else if copy_from_history(&entry.text) {
                    commands.push(StageCommand::NotifyCopied("已复制剪贴板内容"));
                } else {
                    commands.push(StageCommand::NotifyCopied("复制失败，请重试"));
                }
                *close_drawer = true;
            }
            if let Some(i) = pin_idx {
                h.toggle_pin(i);
            }
            if let Some(i) = rm_idx {
                h.remove(i);
            }
        }
        return editing;
    }

    if *yarn_subtab == 2 {
        let f_otp_note = tfont(Surface::Stage, TypeRole::Callout, s);
        let f_title = tfont(Surface::Stage, TypeRole::Headline, s);
        let f_code = tfont(Surface::Stage, TypeRole::Title2, s);
        let f_meta = tfont(Surface::Stage, TypeRole::Footnote, s);
        let f_sender = tfont_w(Surface::Stage, TypeRole::Callout, Weight::Medium, s);
        let on_caramel = ensure_contrast_over(skin.on_accent, skin.caramel, 4.5);
        let email = settings.mail_otp.email.trim();
        let format_rel = |received_unix: i64| -> String {
            if received_unix <= 0 {
                return String::new();
            }
            let diff = now.timestamp() - received_unix;
            if diff < 60 {
                "刚刚".into()
            } else if diff < 3600 {
                format!("{}分钟前", diff / 60)
            } else if diff < 86_400 {
                format!("{}小时前", diff / 3600)
            } else if let Some(dt) = DateTime::from_timestamp(received_unix, 0) {
                let local = dt.with_timezone(&Local);
                if local.date_naive() == now.date_naive() {
                    local.format("%H:%M").to_string()
                } else {
                    local.format("%m-%d").to_string()
                }
            } else {
                String::new()
            }
        };

        if !settings.mail_otp.enabled
            || email.is_empty()
            || matches!(
                mail_snap.phase,
                MailConnectionPhase::Disabled | MailConnectionPhase::NeedsConfig
            )
        {
            let note = if !settings.mail_otp.enabled {
                "开启邮箱验证码守护后，收到登录/校验邮件时进宝会自动叼来验证码，复制或满 60 秒后自动打码防窥~"
            } else if email.is_empty() {
                "还没填好收信邮箱，请先在设置中填写邮箱地址和客户端授权码~"
            } else {
                let detail = mail_snap.resolved_detail().trim();
                if !detail.is_empty() && detail != "未启用邮箱验证码监听" {
                    detail
                } else {
                    "邮箱尚未完成授权配置，请先前往设置完成测试连接~"
                }
            };
            egui::Frame::NONE
                .fill(skin.stage_card)
                .corner_radius(8.0 * s)
                .inner_margin(egui::Margin::symmetric(
                    (10.0 * s).round() as i8,
                    (8.0 * s).round() as i8,
                ))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(note)
                                .font(f_otp_note)
                                .color(skin.text_secondary),
                        )
                        .wrap(),
                    );
                    ui.add_space(6.0 * s);
                    if pill_action_button(ui, "去设置邮箱…", skin.caramel, on_caramel).clicked() {
                        commands.push(StageCommand::OpenSettingsSection(SettingsSection::Mail));
                        *close_drawer = true;
                    }
                });
        } else if mail_snap.phase == MailConnectionPhase::Error {
            let err_col = ensure_contrast_over(skin.coral, skin.stage_card, 4.5);
            let heading = if mail_snap.badge_text.trim().is_empty() {
                "邮箱连接异常"
            } else {
                mail_snap.badge_text.trim()
            };
            let detail = mail_snap.resolved_detail().trim();
            let detail = if detail.is_empty() {
                "连接邮箱失败，请检查网络连接或客户端授权码设置。"
            } else {
                detail
            };
            egui::Frame::NONE
                .fill(skin.stage_card)
                .stroke(Stroke::new(0.85 * s, err_col.gamma_multiply(0.45)))
                .corner_radius(8.0 * s)
                .inner_margin(egui::Margin::symmetric(
                    (10.0 * s).round() as i8,
                    (8.0 * s).round() as i8,
                ))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(egui::RichText::new(heading).font(f_title).color(err_col));
                    ui.add_space(3.0 * s);
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(detail)
                                .font(f_otp_note)
                                .color(skin.text_secondary),
                        )
                        .wrap(),
                    );
                    ui.add_space(6.0 * s);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0 * s;
                        if pill_action_button(ui, "立即查信", skin.caramel, on_caramel).clicked() {
                            commands.push(StageCommand::PollMailNow);
                        }
                        if chip_button(ui, "检查设置", false).clicked() {
                            commands.push(StageCommand::OpenSettingsSection(SettingsSection::Mail));
                            *close_drawer = true;
                        }
                    });
                });
        } else if mail_snap.phase == MailConnectionPhase::Testing {
            let detail = mail_snap.resolved_detail().trim();
            egui::Frame::NONE
                .fill(skin.stage_card)
                .corner_radius(8.0 * s)
                .inner_margin(egui::Margin::symmetric(
                    (10.0 * s).round() as i8,
                    (8.0 * s).round() as i8,
                ))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(
                        egui::RichText::new("正在连接邮箱…")
                            .font(f_title)
                            .color(skin.caramel),
                    );
                    if !detail.is_empty() {
                        ui.add_space(3.0 * s);
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(detail)
                                    .font(f_otp_note)
                                    .color(skin.text_secondary),
                            )
                            .wrap(),
                        );
                    }
                    ui.add_space(6.0 * s);
                    if chip_button(ui, "去设置", false).clicked() {
                        commands.push(StageCommand::OpenSettingsSection(SettingsSection::Mail));
                        *close_drawer = true;
                    }
                });
        } else {
            let status_txt = match mail_snap.inbox_total {
                Some(total) => format!("{email} · 收件箱 {total} 封"),
                None => format!("{email} · 已连接"),
            };
            split_row_right_first(
                ui,
                22.0 * s,
                |ui| {
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(status_txt)
                                .font(f_meta.clone())
                                .color(skin.text_secondary),
                        )
                        .truncate(),
                    );
                },
                |ui| {
                    if chip_button(ui, "立即查信", false).clicked() {
                        commands.push(StageCommand::PollMailNow);
                    }
                },
            );
            ui.add_space(4.0 * s);

            if mail_snap.recent_otps.is_empty() && mail_snap.recent_mails.is_empty() {
                egui::Frame::NONE
                    .fill(skin.stage_card)
                    .corner_radius(8.0 * s)
                    .inner_margin(egui::Margin::symmetric(
                        (10.0 * s).round() as i8,
                        (8.0 * s).round() as i8,
                    ))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(
                                    "已连接 · 正在后台只读守望新验证码邮件，点右上角「立即查信」可马上同步~",
                                )
                                .font(f_otp_note)
                                .color(skin.text_secondary),
                            )
                            .wrap(),
                        );
                    });
            } else {
                egui::ScrollArea::vertical()
                    .id_salt("yarn_otp_scroll")
                    .max_height(190.0 * s)
                    .show(ui, |ui| {
                        for otp in &mail_snap.recent_otps {
                            egui::Frame::NONE
                                .fill(skin.stage_card)
                                .corner_radius(8.0 * s)
                                .inner_margin(egui::Margin::symmetric(
                                    (10.0 * s).round() as i8,
                                    (6.0 * s).round() as i8,
                                ))
                                .show(ui, |ui| {
                                    split_row_right_first(
                                        ui,
                                        26.0 * s,
                                        |ui| {
                                            ui.label(
                                                egui::RichText::new(otp.display_code())
                                                    .font(f_code.clone())
                                                    .color(skin.caramel),
                                            );
                                            ui.add(
                                                egui::Label::new(
                                                    egui::RichText::new(format!(
                                                        "{} · {}",
                                                        otp.sender, otp.received_hhmm
                                                    ))
                                                    .font(f_meta.clone())
                                                    .color(skin.text_secondary),
                                                )
                                                .truncate(),
                                            );
                                        },
                                        |ui| {
                                            if chip_button(ui, "复制", !otp.copied).clicked() {
                                                commands
                                                    .push(StageCommand::CopyOtp(otp.code.clone()));
                                                *close_drawer = true;
                                            }
                                        },
                                    );
                                });
                            ui.add_space(4.0 * s);
                        }

                        if !mail_snap.recent_mails.is_empty() {
                            if !mail_snap.recent_otps.is_empty() {
                                ui.label(
                                    egui::RichText::new("最近邮件")
                                        .font(f_meta.clone())
                                        .color(skin.text_muted),
                                );
                                ui.add_space(2.0 * s);
                            }
                            for item in mail_snap.recent_mails.iter().take(10) {
                                let sender = if item.sender.trim().is_empty() {
                                    "未知发件人"
                                } else {
                                    item.sender.trim()
                                };
                                let raw_subject = if item.subject.trim().is_empty() {
                                    "(无主题)"
                                } else {
                                    item.subject.trim()
                                };
                                let subject =
                                    crate::ui::paw_panel::mail_tab::mask_mail_subject_for_display(
                                        raw_subject,
                                        item.otp_code.as_deref(),
                                        item.received_unix,
                                        &mail_snap.recent_otps,
                                        now.timestamp(),
                                    );
                                let rel = format_rel(item.received_unix);
                                egui::Frame::NONE
                                    .fill(skin.stage_card)
                                    .corner_radius(8.0 * s)
                                    .inner_margin(egui::Margin::symmetric(
                                        (10.0 * s).round() as i8,
                                        (5.0 * s).round() as i8,
                                    ))
                                    .show(ui, |ui| {
                                        ui.set_width(ui.available_width());
                                        split_row_right_first(
                                            ui,
                                            20.0 * s,
                                            |ui| {
                                                ui.add(
                                                    egui::Label::new(
                                                        egui::RichText::new(sender)
                                                            .font(f_sender.clone())
                                                            .color(skin.text_primary),
                                                    )
                                                    .truncate(),
                                                );
                                            },
                                            |ui| {
                                                if let Some(code) = item.otp_code.as_deref() {
                                                    if chip_button(ui, "复制验证码", true).clicked()
                                                    {
                                                        commands.push(StageCommand::CopyOtp(
                                                            code.to_owned(),
                                                        ));
                                                        *close_drawer = true;
                                                    }
                                                }
                                                if !rel.is_empty() {
                                                    ui.label(
                                                        egui::RichText::new(rel)
                                                            .font(f_meta.clone())
                                                            .color(skin.text_muted),
                                                    );
                                                }
                                            },
                                        );
                                        ui.add(
                                            egui::Label::new(
                                                egui::RichText::new(subject)
                                                    .font(f_meta.clone())
                                                    .color(skin.text_secondary),
                                            )
                                            .truncate(),
                                        );
                                    });
                                ui.add_space(4.0 * s);
                            }
                        }
                    });
            }
        }
        return false;
    }

    // 1. 毛线球文件暂存篮（拖入暂存，按住拖出复制，绝不误删原文件）
    let f_sec = tfont_w(Surface::Stage, TypeRole::Callout, Weight::Medium, s);
    split_row_right_first(
        ui,
        22.5 * s,
        |ui| {
            ui.add(
                egui::Label::new(
                    egui::RichText::new(format!(
                        "暂存文件（{}）· 可拖出到微信/桌面",
                        daily.shelf_files.len()
                    ))
                    .font(f_sec)
                    .color(skin.text_secondary),
                )
                .truncate(),
            );
        },
        |ui| {
            if chip_button(ui, "+ 选文件", false).clicked() {
                commands.push(StageCommand::PickShelfFiles);
            }
        },
    );

    if daily.shelf_files.is_empty() {
        let f_empty = tfont(Surface::Stage, TypeRole::Callout, s);
        egui::Frame::NONE
            .fill(skin.sage_soft)
            .corner_radius(8.0 * s)
            .inner_margin(egui::Margin::symmetric(
                (10.0 * s).round() as i8,
                (6.0 * s).round() as i8,
            ))
            .show(ui, |ui| {
                ui.label(
                    egui::RichText::new("把桌面上的常用文档拖到进宝或收纳面板，进宝帮你收着~")
                        .font(f_empty)
                        .color(skin.sage),
                );
            });
    } else {
        let mut remove_idx: Option<usize> = None;
        let f_file = tfont_w(Surface::Stage, TypeRole::Body, Weight::Medium, s);
        egui::ScrollArea::vertical()
            .id_salt("yarn_files_scroll")
            .max_height(68.0 * s)
            .show(ui, |ui| {
                for (i, path) in daily.shelf_files.iter().enumerate() {
                    let name = path
                        .file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or("文件");
                    let mut open_clicked = false;
                    let mut reveal_clicked = false;
                    split_row_right_first(
                        ui,
                        23.0 * s,
                        |ui| {
                            let drag_resp = ui
                                .add(
                                    egui::Label::new(
                                        egui::RichText::new(format!("▪ {name}"))
                                            .font(f_file.clone())
                                            .color(skin.text_primary),
                                    )
                                    .truncate()
                                    .sense(Sense::click_and_drag()),
                                )
                                .on_hover_cursor(CursorIcon::PointingHand);
                            if drag_resp.drag_started() {
                                drag_file_out(path);
                                // 原生模态 SHDoDragDrop 会消化鼠标左键松开消息，返回后必须重置 egui 指针状态避免粘连
                                ui.ctx().input_mut(|i| i.pointer = Default::default());
                            } else if drag_resp.clicked() {
                                open_clicked = true;
                            }
                        },
                        |ui| {
                            if drawer_micro_btn(ui, "×", true, &skin, s).clicked() {
                                remove_idx = Some(i);
                            }
                            if drawer_micro_btn(ui, "目录", false, &skin, s).clicked() {
                                reveal_clicked = true;
                            }
                        },
                    );
                    if open_clicked {
                        open_file_or_reveal(path, false);
                        *close_drawer = true;
                    } else if reveal_clicked {
                        open_file_or_reveal(path, true);
                        *close_drawer = true;
                    }
                }
            });
        if let Some(idx) = remove_idx {
            daily.shelf_files.remove(idx);
            daily.save();
        }
    }

    let hr_y = ui
        .allocate_exact_size(Vec2::new(ui.available_width(), 9.0 * s), Sense::hover())
        .0
        .center()
        .y;
    paint_liquid_hairline(
        ui.painter(),
        ui.min_rect().left(),
        ui.min_rect().right(),
        hr_y,
        &skin,
        s,
    );

    // 2. 轻量每日待办（支持每日自动循环恢复，如“晚上回家铲屎换水”）
    let today_date = now.date_naive();
    let today_str = now.format("%Y-%m-%d").to_string();

    let mut enter_submit = false;
    let mut btn_submit = false;
    let on_caramel = ensure_contrast_over(skin.on_accent, skin.caramel, 4.5);
    split_row_right_first(
        ui,
        26.0 * s,
        |ui| {
            let ew = ui.available_width().max(72.0);
            let edit = ui.add_sized(
                [ew, 25.0 * s],
                egui::TextEdit::singleline(todo_draft).hint_text("记一条待办（回车添加）…"),
            );
            editing |= edit.has_focus()
                || ui.ctx().viewport(|v| v.ime_owns_keys || v.ime_composing);
            enter_submit = !ui.ctx().viewport(|v| v.ime_owns_keys)
                && edit.lost_focus()
                && ui.input(|i| i.key_pressed(egui::Key::Enter));
        },
        |ui| {
            btn_submit = pill_action_button(ui, "添加", skin.caramel, on_caramel).clicked();
            let mode_lbl = if *todo_repeat_daily { "每天" } else { "单次" };
            if chip_button(ui, mode_lbl, *todo_repeat_daily).clicked() {
                *todo_repeat_daily = !*todo_repeat_daily;
            }
        },
    );
    if enter_submit || btn_submit {
        let mask = if *todo_repeat_daily { 0b0111_1111 } else { 0 };
        daily.add_todo(todo_draft, mask);
    }

    ui.add_space(4.0 * s);
    let mut delete_todo: Option<usize> = None;
    let mut edits = Vec::new();
    let f_todo = tfont(Surface::Stage, TypeRole::Body, s);
    let f_loop = tfont(Surface::Stage, TypeRole::Caption, s);
    egui::ScrollArea::vertical()
        .id_salt("yarn_todos_scroll")
        .max_height(74.0 * s)
        .show(ui, |ui| {
            for (idx, item) in daily.todos.iter().enumerate() {
                if !item.scheduled_on(today_date) {
                    continue;
                }
                let mut done = item.is_done(&today_str);
                let repeating = item.is_repeating();
                split_row_right_first(
                    ui,
                    22.5 * s,
                    |ui| {
                        if drawer_check_circle(ui, &mut done, &skin, s) {
                            edits.push(TodoEdit::Toggle(idx));
                        }
                        let txt = egui::RichText::new(&item.text).font(f_todo.clone());
                        ui.add(
                            egui::Label::new(if done {
                                txt.strikethrough().color(skin.text_secondary)
                            } else {
                                txt.color(skin.text_primary)
                            })
                            .truncate(),
                        );
                    },
                    |ui| {
                        if drawer_micro_btn(ui, "×", true, &skin, s).clicked() {
                            delete_todo = Some(idx);
                        }
                        if repeating {
                            ui.label(
                                egui::RichText::new("循环")
                                    .font(f_loop.clone())
                                    .color(skin.sage),
                            );
                        }
                    },
                );
            }
        });
    if let Some(idx) = delete_todo {
        edits.push(TodoEdit::Remove(idx));
    }
    daily.edit_todos(&today_str, edits);

    ui.add_space(6.0 * s);
    let mut toggle_compact = false;
    let mut toggle_peek = false;
    let mut open_settings_clicked = false;
    split_row_right_first(
        ui,
        26.0 * s,
        |ui| {
            let mode_lbl = if settings.compact_mode {
                "完整小窝"
            } else {
                "单猫模式"
            };
            if chip_button(ui, mode_lbl, false).clicked() {
                toggle_compact = true;
            }
            let peek_lbl = if settings.edge_dock.is_some() {
                "唤回桌面"
            } else {
                "贴边探头"
            };
            if chip_button(ui, peek_lbl, settings.edge_dock.is_some()).clicked() {
                toggle_peek = true;
            }
        },
        |ui| {
            if chip_button(ui, "打开小本本…", true).clicked() {
                open_settings_clicked = true;
            }
        },
    );
    if toggle_compact {
        commands.push(StageCommand::ToggleCompactMode);
        *close_drawer = true;
    } else if toggle_peek {
        commands.push(StageCommand::ToggleEdgeDock);
        *close_drawer = true;
    } else if open_settings_clicked {
        commands.push(StageCommand::OpenSettings(None));
        *close_drawer = true;
    }

    editing
}

/// 绘制平滑 8 齿渐开线斜切轮廓齿轮 + 清晰中心轴孔（与百宝袋顶栏齿轮保持一致的工业矢量精度）。
fn paint_drawer_gear_icon(painter: &egui::Painter, center: Pos2, size: f32, color: Color32) {
    let r_tip = size * 0.455;
    let r_root = size * 0.345;
    let r_bore = size * 0.155;
    let sw = safe_clamp_f32(size * 0.088, 0.95, 1.32);
    let teeth = 8usize;
    let step = std::f32::consts::TAU / teeth as f32;
    let mut contour = Vec::with_capacity(teeth * 6);
    for i in 0..teeth {
        let base = i as f32 * step;
        for &(da, rad) in &[
            (-0.27_f32, r_root),
            (-0.185, r_root),
            (-0.115, r_tip),
            (0.115, r_tip),
            (0.185, r_root),
            (0.27, r_root),
        ] {
            let a = base + da;
            contour.push(center + Vec2::new(rad * a.cos(), rad * a.sin()));
        }
    }
    painter.add(egui::Shape::closed_line(contour, Stroke::new(sw, color)));
    painter.circle_stroke(center, r_bore, Stroke::new((sw * 0.96).max(0.92), color));
}

/// 抽屉顶栏设置齿轮圆形按钮：内嵌 8 齿渐开线矢量齿轮。
fn drawer_gear_circle_btn(
    ui: &mut egui::Ui,
    skin: &DesktopSkinPalette,
    s: f32,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(20.5 * s), Sense::click());
    resp.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), "设置")
    });
    if ui.is_rect_visible(rect) {
        let hov = resp.hovered();
        let pressed = resp.is_pointer_button_down_on();
        let k = if pressed { 0.92 } else { 1.0 };
        let sk = s * k;
        let c = rect.center();
        let bg = if hov {
            skin.neutral_chip_hover
        } else {
            skin.stage_card
        };
        let bd = if hov {
            crate::ui::theme::mix_rgb(skin.stage_border, skin.text_secondary, 0.35)
        } else {
            skin.stage_border
        };
        let fg = if hov {
            skin.text_primary
        } else {
            skin.text_secondary
        };
        ui.painter().circle_filled(c, 9.4 * s, bg);
        ui.painter()
            .circle_stroke(c, 9.4 * s, Stroke::new(0.8 * s, bd));
        paint_drawer_gear_icon(ui.painter(), c, 11.8 * sk, fg);
        // 保留透明布局节点以兼容无头测试按符号定位按钮
        let g = ui.painter().layout_no_wrap(
            "⚙".to_string(),
            tfont(Surface::Stage, TypeRole::Caption, s),
            Color32::TRANSPARENT,
        );
        paint_crisp_galley(
            ui.painter(),
            c - g.mesh_bounds.center().to_vec2(),
            g,
            Color32::TRANSPARENT,
        );
    }
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

#[allow(clippy::too_many_arguments)]
fn drawer_header(
    ui: &mut egui::Ui,
    title: &str,
    paw_style: &PawCushionStyle,
    paw_orb_toggles_panel: bool,
    reduce_motion: bool,
    settings_command: StageCommand,
    settings_label: Option<&str>,
    show_close_btn: bool,
    commands: &mut Vec<StageCommand>,
    close_drawer: &mut bool,
) {
    let s = active_drawer_scale(ui.ctx());
    let skin = active_desktop_skin(ui.ctx());
    let f_title = tfont(Surface::Stage, TypeRole::Title2, s);
    let mut toggle_paw_panel = false;
    let mut open_settings = false;
    let mut close_clicked = false;
    split_row_right_first(
        ui,
        24.0 * s,
        |ui| {
            ui.spacing_mut().item_spacing.x = 6.5 * s;
            let sense = if paw_orb_toggles_panel {
                Sense::click()
            } else {
                Sense::hover()
            };
            let (r, orb_resp) = ui.allocate_exact_size(Vec2::splat(21.0 * s), sense);
            let hov_t = if paw_orb_toggles_panel {
                orb_resp.widget_info(|| {
                    egui::WidgetInfo::labeled(
                        egui::WidgetType::Button,
                        ui.is_enabled(),
                        "百宝袋",
                    )
                });
                ui.ctx().animate_bool_with_time(
                    ui.id().with("drawer_hdr_paw_orb_hv"),
                    orb_resp.hovered(),
                    if reduce_motion { 0.0 } else { 0.14 },
                )
            } else {
                0.0
            };
            if ui.is_rect_visible(r) {
                paint_treasure_bag_cushion(
                    ui.painter(),
                    r.center(),
                    19.5 * s,
                    paw_style,
                    hov_t,
                    false,
                    1.0,
                    PawBagIcon::Paw,
                    false,
                );
            }
            if paw_orb_toggles_panel
                && orb_resp
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .clicked()
            {
                toggle_paw_panel = true;
            }
            ui.add(
                egui::Label::new(
                    egui::RichText::new(title)
                        .font(f_title)
                        .color(skin.text_primary),
                )
                .truncate(),
            );
        },
        |ui| {
            ui.spacing_mut().item_spacing.x = 5.0 * s;
            if show_close_btn {
                let (close_r, close_resp) =
                    ui.allocate_exact_size(Vec2::splat(20.5 * s), Sense::click());
                if ui.is_rect_visible(close_r) {
                    let hov = close_resp.hovered();
                    let bg = if hov { skin.coral_soft } else { skin.stage_card };
                    let bd = if hov {
                        Color32::from_rgba_unmultiplied(
                            skin.coral.r(),
                            skin.coral.g(),
                            skin.coral.b(),
                            120,
                        )
                    } else {
                        skin.stage_border
                    };
                    let fg = if hov {
                        skin.coral
                    } else {
                        skin.text_secondary
                    };
                    ui.painter().circle_filled(close_r.center(), 9.4 * s, bg);
                    ui.painter()
                        .circle_stroke(close_r.center(), 9.4 * s, Stroke::new(0.8 * s, bd));
                    let d = 2.9 * s;
                    let c = close_r.center();
                    ui.painter().line_segment(
                        [c - Vec2::splat(d), c + Vec2::splat(d)],
                        Stroke::new(1.4 * s, fg),
                    );
                    ui.painter().line_segment(
                        [Pos2::new(c.x - d, c.y + d), Pos2::new(c.x + d, c.y - d)],
                        Stroke::new(1.4 * s, fg),
                    );
                }
                if close_resp
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .clicked()
                {
                    close_clicked = true;
                }
            }
            let settings = if let Some(label) = settings_label {
                chip_button(ui, label, false)
            } else {
                drawer_gear_circle_btn(ui, &skin, s)
            };
            if settings.clicked() {
                open_settings = true;
            }
        },
    );
    if toggle_paw_panel {
        commands.push(StageCommand::TogglePawPanel);
        *close_drawer = true;
    } else if open_settings {
        commands.push(settings_command);
        *close_drawer = true;
    } else if close_clicked {
        *close_drawer = true;
    }
    ui.add_space(3.0 * s);
}
