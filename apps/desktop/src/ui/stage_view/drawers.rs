mod controls;
mod nest_bowl;
mod yarn;

pub(super) use controls::split_row_right_first;
use nest_bowl::{render_bed_drawer, render_bowl_drawer};
use yarn::render_yarn_drawer;

use super::{safe_clamp_f32, ActiveDrawer, StageCommand, StageRenderer};
use crate::assist::mail_otp::MailStatusSnapshot;
use crate::assist::safe_clipboard::SafeClipboardService;
use crate::care::WeatherPairSnapshot;
use crate::config::{DailyState, EdgeDock, PetDisplayMode, Settings};
use crate::pet::behavior::StageEvaluator;
use crate::shell::native_stage::{
    rect_to_px, COMPACT_STAGE_H, COMPACT_STAGE_W, INTERACTION_PANEL_SIZE,
};
use crate::ui::motion::{step_spring_1d, SpringPreset};
use crate::ui::office::desk as office_desk;
use crate::ui::theme::{
    apply_base_text_styles, build_live_liquid_glass_shell_shapes, commit_card_shadow,
    paint_desktop_panel_decor, reserve_card_shadow, set_active_drawer_scale, DesktopSkinPalette,
    PawCushionStyle,
};
use chrono::{DateTime, Local};
use eframe::egui::{self, Color32, Id, Order, Pos2, Rect, Stroke, Vec2};

const NEST_CONTENT_SCALE: f32 = 0.69;
const SCROLL_DRAWER_MAX_HEIGHT: f32 = 264.0;

const fn nest_drawer_height(mode: PetDisplayMode) -> f32 {
    match mode {
        PetDisplayMode::Daily => INTERACTION_PANEL_SIZE.y,
        PetDisplayMode::Office => 126.0,
        PetDisplayMode::Docked => 116.0,
        PetDisplayMode::Hidden => 96.0,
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
        let drawer_mounted =
            active_drawer.is_some() && self.last_drawer_open == *active_drawer;
        let drawer_viewport_ready = self.viewport.is_none()
            || (stage_h >= COMPACT_STAGE_H - 1.0
                && stage_w >= COMPACT_STAGE_W - 1.0
                && (drawer_mounted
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
            let _ = ui_s;
            let narrow_canvas = is_narrow || stage_w <= COMPACT_STAGE_W + 20.0;
            let fixed_nest = drawer == ActiveDrawer::Bed;
            let stage_zoom = if cfg!(windows) && settings.stage_scale.is_finite() {
                settings.stage_scale.max(0.25)
            } else {
                1.0
            };
            // 所有桌宠互动抽屉统一保持 50% 缩放参考物理尺寸，不随桌宠放大或缩小而改变大小。
            let d_s = NEST_CONTENT_SCALE / stage_zoom;
            let margin_edge = 4.0 / stage_zoom;
            let card_w = (INTERACTION_PANEL_SIZE.x / stage_zoom)
                .min((stage_w - 2.0 * margin_edge).max(1.0));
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
            let bar_gap = 8.0 / stage_zoom;
            let min_scroll_drawer_h =
                (110.0 / stage_zoom).min((stage_h - margin_edge * 2.0).max(1.0));
            let cap_scroll_drawer_h = SCROLL_DRAWER_MAX_HEIGHT / stage_zoom;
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
                let avail_above = (bar.min.y - bar_gap - margin_edge).max(0.0);
                let avail_below = (stage_h - margin_edge - (bar.max.y + bar_gap)).max(0.0);
                if avail_above >= avail_below {
                    let pet_gap = 36.0 / stage_zoom;
                    let bottom_gap = if docked.is_none()
                        && (bar.min.y - pet_gap - margin_edge) >= 230.0 / stage_zoom
                    {
                        pet_gap
                    } else {
                        bar_gap
                    };
                    let bottom_y = safe_clamp_f32(
                        bar.min.y - bottom_gap,
                        margin_edge + min_scroll_drawer_h,
                        stage_h - margin_edge,
                    );
                    let max_h = safe_clamp_f32(
                        (bottom_y - margin_edge).min(cap_scroll_drawer_h),
                        min_scroll_drawer_h,
                        (stage_h - margin_edge * 2.0).max(min_scroll_drawer_h),
                    );
                    let c_rect = Rect::from_min_max(
                        Pos2::new(0.0, margin_edge),
                        Pos2::new(
                            stage_w,
                            (bar.min.y - bar_gap).max(margin_edge + min_scroll_drawer_h),
                        ),
                    );
                    (
                        egui::Align2::CENTER_BOTTOM,
                        Pos2::new(center_x, bottom_y),
                        max_h,
                        c_rect,
                    )
                } else {
                    let top_y = safe_clamp_f32(
                        bar.max.y + bar_gap,
                        margin_edge,
                        stage_h - margin_edge - min_scroll_drawer_h,
                    );
                    let max_h = safe_clamp_f32(
                        (stage_h - margin_edge - top_y).min(cap_scroll_drawer_h),
                        min_scroll_drawer_h,
                        (stage_h - margin_edge * 2.0).max(min_scroll_drawer_h),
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
                let top_y = 8.0 / stage_zoom;
                let max_h = safe_clamp_f32(
                    (stage_h - top_y - margin_edge).min(cap_scroll_drawer_h),
                    min_scroll_drawer_h,
                    (stage_h - margin_edge * 2.0).max(min_scroll_drawer_h),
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
            let max_scroll_h = (inner_height - 6.0 / stage_zoom).max(96.0 / stage_zoom);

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
                    ui.spacing_mut().interact_size *= d_s;
                    if fixed_nest {
                        ui.set_clip_rect(constrain_rect);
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
                                stage.window_perch.as_ref(),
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
            let hit_padding = 1.5 / stage_zoom;
            ui_rects_px.push(rect_to_px(drawer_rect.expand(hit_padding), ppp));

            // 点击抽屉外部空白或按 Esc 时温和收起；避开底部胶囊与道具热区避免按下关闭、松手又重开
            let ime_active = ctx.viewport(|v| v.ime_owns_keys || v.ime_composing);
            if close_drawer || (!ime_active && ctx.input(|i| i.key_pressed(egui::Key::Escape))) {
                *active_drawer = None;
                self.dismiss_press_latch = false;
            } else if !ime_active && pointer_pressed && !over_dock_or_prop {
                if let Some(cpos) = cursor_in_window {
                    if !drawer_rect.expand(8.0 / stage_zoom).contains(cpos) {
                        *active_drawer = None;
                        self.dismiss_press_latch = true;
                    }
                }
            }
        }
    }
}
