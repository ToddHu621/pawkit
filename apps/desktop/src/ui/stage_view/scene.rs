use super::icons::{
    paint_bed_front_rim_mesh, paint_ceramic_mug, paint_muzzle_in_opening, paint_rotated_quad,
    paint_subpixel_quad, paint_subpixel_quad_alpha, scale_color_alpha, step_prop_alpha,
};
use super::{safe_clamp_f32, stationary_prop_rects, ActiveDrawer, StageRenderer};
use crate::care::Pomodoro;
use crate::config::{Activity, DailyState, EdgeDock, Settings};
use crate::pet::behavior::{Phase, StageEvaluator, EAT_STATION_X, WATER_STATION_X};
use crate::pet::jb6_book::EdgePeekSprite;
use crate::pet::touch_deform::AlphaMask128;
use crate::shell::native_stage::{
    rect_to_px, EdgeCarryPose, PeekTransform, PropHitBox, COMPACT_STAGE_W, COMPACT_X_OFFSET,
    FULL_STAGE_W, STAGE_Y_OFFSET,
};
use crate::ui::office::desk as office_desk;
use crate::ui::theme::{
    paint_crisp_galley, paint_paw_icon, soft_card_shadow, tfont, DesktopSkinPalette, Surface,
    TypeRole, CARAMEL, CREAM_CARD, SAGE,
};
use eframe::egui::{self, Color32, CursorIcon, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};
use std::sync::Arc;

pub(super) struct EdgePeekSurface {
    pub(super) dock: EdgeDock,
    pub(super) rect: Rect,
    mask: AlphaMask128,
}

impl EdgePeekSurface {
    pub(super) fn new(dock: EdgeDock, anchor: Pos2, bounds: Rect, sprite: &EdgePeekSprite) -> Self {
        let src = Vec2::new(sprite.image.width as f32, sprite.image.height as f32);
        let max = match dock {
            EdgeDock::Bottom => Vec2::new(117.0, 84.0),
            _ => Vec2::new(83.0, 132.0),
        };
        let size = src * (max.x / src.x).min(max.y / src.y);
        let top = anchor.y - size.y * 0.58;
        let min = match dock {
            EdgeDock::Left => Pos2::new(bounds.left(), top),
            EdgeDock::Right => Pos2::new(bounds.right() - size.x, top),
            EdgeDock::Bottom => Pos2::new(anchor.x - size.x * 0.5, bounds.bottom() - size.y),
        };
        let mut mask = sprite.mask.clone();
        if dock == EdgeDock::Right {
            for row in mask.bits.as_chunks_mut::<2>().0 {
                let left = row[0];
                row[0] = row[1].reverse_bits();
                row[1] = left.reverse_bits();
            }
        }
        Self {
            dock,
            rect: Rect::from_min_size(min, size),
            mask,
        }
    }

    pub(super) fn hit(&self, p: Pos2) -> bool {
        self.rect.contains(p)
            && self.mask.hit(
                (p.x - self.rect.left()) / self.rect.width(),
                (p.y - self.rect.top()) / self.rect.height(),
                1,
            )
    }
}

#[derive(Clone, Copy)]
pub(super) struct WaterBowlPlacement {
    pub(super) compact: bool,
    pub(super) world: Rect,
    pub(super) at_station: bool,
}

pub(super) struct PropAlphaInput<'a> {
    pub(super) stage: &'a StageEvaluator,
    pub(super) settings: &'a Settings,
    pub(super) docked: Option<EdgeDock>,
    pub(super) compact: bool,
    pub(super) stage_w: f32,
    pub(super) oy: f32,
    pub(super) cam_shift: Vec2,
    pub(super) cat_win_x: f32,
    pub(super) dt_anim: f32,
    pub(super) active_drawer: Option<ActiveDrawer>,
    pub(super) is_water_bubble: bool,
}

pub(super) struct PropRects {
    pub(super) bed_rect: Rect,
    pub(super) bowl_rect: Rect,
    pub(super) water_bowl_rect: Rect,
    pub(super) yarn_rect: Rect,
}

pub(super) struct StageCanvasInput<'a> {
    pub(super) stage: &'a StageEvaluator,
    pub(super) settings: &'a Settings,
    pub(super) daily: &'a DailyState,
    pub(super) pomo: Pomodoro,
    pub(super) skin: &'a DesktopSkinPalette,
    pub(super) music_title: Option<&'a str>,
    pub(super) ppp: f32,
    pub(super) ui_s: f32,
    pub(super) peek_s: f32,
    pub(super) docked: Option<EdgeDock>,
    pub(super) compact: bool,
    pub(super) stage_w: f32,
    pub(super) stage_h: f32,
    pub(super) ox: f32,
    pub(super) oy: f32,
    pub(super) stage_bounds: Rect,
    pub(super) dt_anim: f32,
    pub(super) hovered_files_count: usize,
    pub(super) pointer_released: bool,
    pub(super) secondary_clicked: bool,
    pub(super) edge_carry: Option<EdgeCarryPose>,
    pub(super) dock_sprite: Option<&'a Arc<EdgePeekSprite>>,
    pub(super) cat_rect: Rect,
    pub(super) cat_win_x: f32,
    pub(super) bed_rect: Rect,
    pub(super) bowl_rect: Rect,
    pub(super) water_bowl_rect: Rect,
    pub(super) yarn_rect: Rect,
    pub(super) ground_in_win_desktop: f32,
    pub(super) office_scene: Option<office_desk::DeskLayout>,
    pub(super) office_head: Option<&'a office_desk::OfficeHead>,
    pub(super) has_pet_items: bool,
    pub(super) has_active_drawer: bool,
    pub(super) has_bubble: bool,
    pub(super) cursor_in_window: Option<Pos2>,
}

pub(super) struct StageCanvasOutput {
    pub(super) hit_cat_rect: Rect,
    pub(super) hit_cat_mask: AlphaMask128,
    pub(super) visual_extra_rects_px: Vec<(i32, i32, i32, i32)>,
    pub(super) paw_cat_mask_rect: Rect,
    pub(super) dock_paw_anchor: Option<Pos2>,
    pub(super) visible_cat_rect: Rect,
    pub(super) clicked_prop: Option<ActiveDrawer>,
    pub(super) clicked_cat: bool,
    pub(super) double_clicked_cat: bool,
    pub(super) over_dock_or_prop: bool,
    pub(super) drawer_anchor_bar: Option<Rect>,
    pub(super) near_cat_for_paw: bool,
}

impl StageRenderer {
    pub(crate) fn ground_props_stowed(&self) -> bool {
        self.bed_alpha == 0.0 && self.bowl_alpha == 0.0
            && self.water_alpha == 0.0 && self.yarn_alpha == 0.0
    }

    /// Fold up visible ground props at their stations while the cat finishes its action.
    pub(super) fn stow_ground_props(&mut self, dt: f32) -> bool {
        self.bowl_linger = 0.0;
        self.yarn_linger = 0.0;
        self.water_show_secs = 0.0;
        self.prop_action_feedback = None;
        let mut animating = false;
        for alpha in [&mut self.bed_alpha, &mut self.bowl_alpha, &mut self.water_alpha, &mut self.yarn_alpha] {
            animating |= step_prop_alpha(alpha, false, dt);
        }
        if self.water_alpha == 0.0 {
            self.water_bowl_world = None;
        }
        animating
    }

    pub(super) fn update_prop_rects_and_alphas(
        &mut self,
        input: PropAlphaInput<'_>,
        peek_animating: &mut bool,
    ) -> PropRects {
        let PropAlphaInput {
            stage,
            settings,
            docked,
            compact,
            stage_w,
            oy,
            cam_shift,
            cat_win_x,
            dt_anim,
            active_drawer,
            is_water_bubble,
        } = input;

        let cat_clip = stage.displayed_clip();
        let drink_pose = cat_clip.is_some_and(|(clip, _)| clip == "drink");
        let food_contact = stage.atlas.landmarks.bowl_contact("eat");
        let water_contact = stage.atlas.landmarks.bowl_contact("drink");
        let (bed_w, bowl_w, wb_w, yarn_w) = placed_prop_world_rects(stage, compact);
        let bed_rect = bed_w.translate(-cam_shift);
        let bowl_rect = bowl_w.translate(-cam_shift);
        let mut water_bowl_rect = wb_w.translate(-cam_shift);
        let yarn_rect = yarn_w.translate(-cam_shift);

        // 按需浮现独立静止道具状态机：一般状态下完全隐藏窝/毛线球/饭碗/水碗，且物件锚定在独立工位绝不随猫滑动
        self.water_show_secs = (self.water_show_secs - dt_anim).max(0.0);
        if let Some((_, elapsed)) = &mut self.prop_action_feedback {
            *elapsed += dt_anim;
            if *elapsed >= 0.66 || docked.is_some() {
                self.prop_action_feedback = None;
            } else {
                *peek_animating = true;
            }
        }
        if docked.is_some() {
            self.bed_alpha = 0.0;
            self.bowl_alpha = 0.0;
            self.water_alpha = 0.0;
            self.water_bowl_world = None;
            self.yarn_alpha = 0.0;
            self.bowl_linger = 0.0;
            self.yarn_linger = 0.0;
        } else if self.stowing_ground_props {
            if let Some(placement) = self.water_bowl_world.filter(|b| b.compact == compact) {
                water_bowl_rect = placement.world.translate(-cam_shift);
            }
            *peek_animating |= self.stow_ground_props(dt_anim);
        } else {
            // Contact-calibrated bowls fade in once the cat faces the opening.
            // A fixed bowl may be on the far side of the station during a leftward approach.
            let meal_pose = cat_clip.is_some_and(|(clip, _)| clip == "eat");
            let waiting_for_food_pose =
                food_contact.is_some() && stage.behavior.desired == Activity::Eat && !meal_pose;
            let eating_now = (stage.behavior.current == Activity::Eat
                && matches!(stage.behavior.phase, Phase::Rest | Phase::Preparing))
                || (stage.behavior.desired == Activity::Eat
                    && !waiting_for_food_pose
                    && matches!(
                        stage.behavior.phase,
                        Phase::Walking
                            | Phase::Arriving
                            | Phase::Standing
                            | Phase::Lowering
                            | Phase::Settling
                    ));
            if eating_now {
                self.bowl_linger = 1.2;
            } else {
                self.bowl_linger = (self.bowl_linger - dt_anim).max(0.0);
            }
            let want_bowl =
                eating_now || self.bowl_linger > 0.0 || active_drawer == Some(ActiveDrawer::Bowl);

            let waiting_for_drink_pose = water_contact.is_some()
                && stage.behavior.desired == Activity::Drink
                && !drink_pose
                && !stage.behavior.drinking_active
                && stage.behavior.current != Activity::Drink;
            let using_water_station = drink_pose
                || (stage.behavior.current == Activity::Drink
                    && matches!(stage.behavior.phase, Phase::Rest | Phase::Preparing))
                || (stage.behavior.desired == Activity::Drink && !waiting_for_drink_pose);
            let water_feedback = self
                .prop_action_feedback
                .is_some_and(|(act, _)| act == Activity::Drink)
                || self.water_show_secs > 0.0
                || is_water_bubble;
            let want_water = stage.behavior.drinking_active
                || using_water_station
                || (!waiting_for_drink_pose && water_feedback)
                || active_drawer == Some(ActiveDrawer::Bowl);
            if using_water_station
                || stage.behavior.drinking_active
                || active_drawer == Some(ActiveDrawer::Bowl)
            {
                self.water_bowl_world = Some(WaterBowlPlacement {
                    compact,
                    world: wb_w,
                    at_station: true,
                });
            } else if let Some(bowl) = self
                .water_bowl_world
                .filter(|bowl| bowl.compact == compact && self.water_alpha > 0.01)
            {
                // Keep the existing bowl stationary while the action ends or fades out.
                water_bowl_rect = bowl.world.translate(-cam_shift);
            } else if want_water {
                if !compact
                    && (water_bowl_rect.min.x < 8.0
                        || water_bowl_rect.max.x > stage_w - 8.0
                        || (water_bowl_rect.max.x > cat_win_x - 36.0
                            && water_bowl_rect.min.x < cat_win_x + 36.0))
                {
                    let wb_right = cat_win_x + 46.0;
                    let wb_x = if wb_right + 60.0 <= stage_w - 6.0 {
                        wb_right
                    } else {
                        safe_clamp_f32(cat_win_x - 46.0 - 60.0, 6.0, stage_w - 66.0)
                    };
                    water_bowl_rect =
                        Rect::from_min_size(Pos2::new(wb_x, 263.8 + oy), Vec2::new(60.0, 35.0));
                }
                self.water_bowl_world = Some(WaterBowlPlacement {
                    compact,
                    world: water_bowl_rect.translate(cam_shift),
                    at_station: false,
                });
            } else {
                self.water_bowl_world = None;
            }

            let playing_now = stage.behavior.desired == Activity::Play
                || stage.play_ball_in_motion()
                || (stage.behavior.current == Activity::Play
                    && matches!(stage.behavior.phase, Phase::Rest | Phase::Preparing));
            if playing_now {
                self.yarn_linger = 1.0;
            } else {
                self.yarn_linger = (self.yarn_linger - dt_anim).max(0.0);
            }
            // 毛线球是玩具，收纳抽屉由百宝袋和菜单独立打开。
            let want_yarn = playing_now || self.yarn_linger > 0.0;

            let sleeping_in_bed = (stage.behavior.current == Activity::BedSleep
                && matches!(
                    stage.behavior.phase,
                    Phase::Rest | Phase::Preparing | Phase::Rising
                ))
                || (stage.behavior.desired == Activity::BedSleep
                    && matches!(
                        stage.behavior.phase,
                        Phase::Arriving | Phase::Lowering | Phase::Settling
                    ));
            let want_bed = !compact
                && settings.show_bed_when_sleeping
                && (sleeping_in_bed || stage.behavior.on_bed_level());

            *peek_animating |= step_prop_alpha(&mut self.bed_alpha, want_bed, dt_anim);
            *peek_animating |= step_prop_alpha(&mut self.bowl_alpha, want_bowl, dt_anim);
            *peek_animating |= step_prop_alpha(&mut self.water_alpha, want_water, dt_anim);
            *peek_animating |= step_prop_alpha(&mut self.yarn_alpha, want_yarn, dt_anim);
        }

        PropRects {
            bed_rect,
            bowl_rect,
            water_bowl_rect,
            yarn_rect,
        }
    }

    pub(super) fn render_stage_canvas(
        &mut self,
        ctx: &egui::Context,
        input: StageCanvasInput<'_>,
        ui_rects_px: &mut Vec<(i32, i32, i32, i32)>,
        prop_hits: &mut Vec<PropHitBox>,
        paw_avoid_rects: &mut Vec<Rect>,
        peek_animating: &mut bool,
    ) -> StageCanvasOutput {
        let StageCanvasInput {
            stage,
            settings,
            daily,
            pomo,
            skin,
            music_title,
            ppp,
            ui_s,
            peek_s,
            docked,
            compact,
            stage_w,
            stage_h,
            ox,
            oy,
            stage_bounds,
            dt_anim,
            hovered_files_count,
            pointer_released,
            secondary_clicked,
            edge_carry,
            dock_sprite,
            cat_rect,
            cat_win_x,
            bed_rect,
            bowl_rect,
            water_bowl_rect,
            yarn_rect,
            ground_in_win_desktop,
            office_scene,
            office_head,
            has_pet_items,
            has_active_drawer,
            has_bubble,
            cursor_in_window,
        } = input;

        let panel_frame = egui::Frame::NONE.fill(Color32::TRANSPARENT);
        let mut clicked_prop: Option<ActiveDrawer> = None;
        let mut clicked_cat = false;
        let mut double_clicked_cat = false;
        let mut hit_cat_rect = cat_rect;
        let mut hit_cat_mask = stage.current_mask.clone();
        let mut visual_extra_rects_px = Vec::new();
        let mut paw_cat_mask_rect = cat_rect;
        let mut dock_paw_anchor = None;
        let mut visible_cat_rect = cat_rect;
        let mut over_dock_or_prop = false;
        let mut drawer_anchor_bar: Option<Rect> = None;
        let mut near_cat_for_paw = false;

        let cat_clip = stage.displayed_clip();
        let food_contact = stage.atlas.landmarks.bowl_contact("eat");
        let water_contact = stage.atlas.landmarks.bowl_contact("drink");

        egui::CentralPanel::default()
            .frame(panel_frame)
            .show(ctx, |ui| {
                let painter = ui.painter();

                if stage.window_perch.is_some_and(|perch| perch.rail_obscured()) {
                    hit_cat_mask = Default::default();
                    visible_cat_rect = Rect::from_min_max(cat_rect.center(), cat_rect.center());
                } else if let Some(carry) = edge_carry {
                    if let Some(tex) = &self.cat_tex {
                        paint_subpixel_quad_alpha(painter, tex.id(), carry.sprite, 1.0);
                    }
                    hit_cat_rect = carry.sprite;
                    paw_cat_mask_rect = carry.sprite;
                    visible_cat_rect = carry.visible;
                } else if let Some(dock) = docked {
                    let peek_time = if settings.paw_reduce_motion {
                        0.0
                    } else {
                        stage.life_time as f32
                    };
                    let pre_tf = PeekTransform::new(
                        dock,
                        stage_w,
                        stage_h,
                        self.peek_along_pt,
                        self.peek_lean,
                        peek_time,
                    );
                    let cursor_inside_stage =
                        cursor_in_window.filter(|p| stage_bounds.expand(2.0).contains(*p));
                    let dock_anchor =
                        PeekTransform::new(dock, stage_w, stage_h, self.peek_along_pt, 0.0, 0.0)
                            .anchor_win;
                    self.edge_peek_surface = dock_sprite
                        .map(|sprite| EdgePeekSurface::new(dock, dock_anchor, stage_bounds, sprite));
                    let near_cat_raw = cursor_inside_stage.is_some_and(|p| {
                        if let Some(surface) = &self.edge_peek_surface {
                            surface.hit(p)
                        } else {
                            let spt = pre_tf.window_to_stage(
                                p.x,
                                p.y,
                                stage.behavior.x,
                                stage.behavior.y,
                            );
                            stage.near_cat(spt).0
                        }
                    });
                    let hover_suppressed = self.wheel_zoom_blocks_hover(ctx)
                        || (self.suppress_hover_ui && !has_active_drawer)
                        || (!self.hide_beside_paw
                            && (self.paw_panel.open
                                || self.paw_panel.contains_pointer(cursor_in_window)));
                    let near_cat = near_cat_raw && !hover_suppressed;
                    near_cat_for_paw = near_cat;

                    dock_paw_anchor = Some(dock_anchor);
                    if hover_suppressed {
                        self.peek_hover_grace = 0.0;
                    } else if near_cat {
                        self.peek_hover_grace = 0.36;
                    } else {
                        self.peek_hover_grace = (self.peek_hover_grace - dt_anim).max(0.0);
                    }

                    let target_lean = if dock_sprite.is_none()
                        && (near_cat
                            || self.peek_hover_grace > 0.0
                            || has_bubble
                            || has_active_drawer
                            || hovered_files_count > 0)
                    {
                        1.0
                    } else {
                        0.0
                    };
                    let blend = if settings.paw_reduce_motion {
                        1.0
                    } else {
                        1.0 - (-dt_anim * 12.0).exp()
                    };
                    self.peek_lean += (target_lean - self.peek_lean) * blend;
                    if (target_lean - self.peek_lean).abs() > 0.008 {
                        *peek_animating = true;
                    } else {
                        self.peek_lean = target_lean;
                    }

                    let peek_tf = PeekTransform::new(
                        dock,
                        stage_w,
                        stage_h,
                        self.peek_along_pt,
                        self.peek_lean,
                        peek_time,
                    );
                    let (clamped_cat, warped) = if let Some(surface) = &self.edge_peek_surface {
                        (surface.rect, surface.mask.clone())
                    } else {
                        let bounds = peek_tf.clamped_window_bounds(stage_w, stage_h);
                        let mask = stage.current_mask.warp_from_window(
                            [bounds.min.x, bounds.min.y],
                            [bounds.width(), bounds.height()],
                            |wx, wy| peek_tf.window_to_uv(wx, wy),
                        );
                        (bounds, mask)
                    };
                    visible_cat_rect = if let Some((u0, v0, u1, v1)) = warped.opaque_bounds_uv() {
                        Rect::from_min_max(
                            Pos2::new(
                                clamped_cat.min.x + u0 * clamped_cat.width(),
                                clamped_cat.min.y + v0 * clamped_cat.height(),
                            ),
                            Pos2::new(
                                clamped_cat.min.x + u1 * clamped_cat.width(),
                                clamped_cat.min.y + v1 * clamped_cat.height(),
                            ),
                        )
                    } else {
                        clamped_cat
                    };
                    hit_cat_rect = clamped_cat;
                    hit_cat_mask = warped;
                    paw_cat_mask_rect = clamped_cat;

                    let clipped = painter.with_clip_rect(stage_bounds);

                    if dock_sprite.is_none() && visible_cat_rect.is_positive() {
                        let shadow = Rect::from_center_size(
                            Pos2::new(visible_cat_rect.center().x, visible_cat_rect.max.y - 1.0),
                            Vec2::new(visible_cat_rect.width() * 0.88, 6.0),
                        );
                        clipped.rect_filled(
                            shadow,
                            3.0,
                            scale_color_alpha(skin.text_primary, 0.14),
                        );
                    }

                    // 外部拖入文件靠近探头进宝时浮现鼠尾草绿接收光环
                    if hovered_files_count > 0 {
                        let c = visible_cat_rect.center();
                        clipped.circle_filled(
                            c,
                            46.0,
                            Color32::from_rgba_unmultiplied(108, 146, 102, 46),
                        );
                        clipped.circle_stroke(c, 46.0, Stroke::new(1.8_f32, SAGE));
                    }

                    if let (Some(surface), Some((sprite, tex))) =
                        (&self.edge_peek_surface, &self.edge_peek_tex)
                    {
                        let uv = if dock == EdgeDock::Right {
                            Rect {
                                min: Pos2::new(1.0, 0.0),
                                max: Pos2::new(0.0, 1.0),
                            }
                        } else {
                            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0))
                        };
                        clipped.image(tex.id(), surface.rect, uv, Color32::WHITE);
                        if let Some(eyes) = sprite.eyes.as_ref().filter(|_| !settings.paw_reduce_motion) {
                            super::edge_blink::paint(&clipped, tex.id(), surface.rect, eyes, dock == EdgeDock::Right);
                        }
                    } else if let Some(tex) = &self.cat_tex {
                        paint_rotated_quad(&clipped, tex.id(), peek_tf.quad_vertices());
                    }

                    // 番茄专注进行中时，在探头内侧显示小巧倒计时胶囊
                    if let Some(remaining) = pomo.remaining_seconds() {
                        let is_break = pomo.is_break();
                        let is_paused = pomo.is_paused();
                        let mins = remaining / 60;
                        let secs = remaining % 60;
                        let label = if is_paused {
                            format!("暂停 {:02}:{:02}", mins, secs)
                        } else if is_break {
                            format!("休息 {:02}:{:02}", mins, secs)
                        } else {
                            format!("专注 {:02}:{:02}", mins, secs)
                        };
                        let g = painter.layout_no_wrap(
                            label,
                            tfont(Surface::Stage, TypeRole::Headline, peek_s),
                            CREAM_CARD,
                        );
                        let pill_size = g.size() + Vec2::new(16.0 * peek_s, 7.0 * peek_s);
                        let half_w = pill_size.x * 0.5;
                        let half_h = pill_size.y * 0.5;
                        let p_center = match dock {
                            EdgeDock::Right => Pos2::new(
                                safe_clamp_f32(
                                    visible_cat_rect.min.x - half_w - 10.0,
                                    half_w + 8.0,
                                    stage_w - half_w - 8.0,
                                ),
                                safe_clamp_f32(
                                    peek_tf.anchor_win.y - 26.0 * peek_s,
                                    half_h + 8.0,
                                    stage_h - half_h - 8.0,
                                ),
                            ),
                            EdgeDock::Left => Pos2::new(
                                safe_clamp_f32(
                                    visible_cat_rect.max.x + half_w + 10.0,
                                    half_w + 8.0,
                                    stage_w - half_w - 8.0,
                                ),
                                safe_clamp_f32(
                                    peek_tf.anchor_win.y - 26.0 * peek_s,
                                    half_h + 8.0,
                                    stage_h - half_h - 8.0,
                                ),
                            ),
                            EdgeDock::Bottom => Pos2::new(
                                safe_clamp_f32(
                                    peek_tf.anchor_win.x,
                                    half_w + 8.0,
                                    stage_w - half_w - 8.0,
                                ),
                                (visible_cat_rect.min.y - half_h - 10.0).max(half_h + 8.0),
                            ),
                        };
                        let pill = Rect::from_center_size(p_center, pill_size);
                        let r_rad = pill_size.y * 0.5;
                        soft_card_shadow(painter, pill, r_rad);
                        painter.rect_filled(pill, r_rad, if is_break { SAGE } else { CARAMEL });
                        paint_crisp_galley(painter, pill.center() - g.size() * 0.5, g, CREAM_CARD);
                        ui_rects_px.push(rect_to_px(pill, ppp));
                        paw_avoid_rects.push(pill);
                    }

                    // 贴边探头下的点击 / 双击 / 右键采集
                    if let Some(cpos) = cursor_inside_stage {
                        let over_open_ui = ui_rects_px.iter().any(|&(l, t, r, b)| {
                            let px = (cpos.x * ppp).round() as i32;
                            let py = (cpos.y * ppp).round() as i32;
                            px >= l && px < r && py >= t && py < b
                        });
                        if near_cat_raw && !over_open_ui {
                            if secondary_clicked && !self.dismiss_press_latch {
                                clicked_prop = Some(ActiveDrawer::Bed);
                            }
                            if !self.dismiss_press_latch
                                && ctx.input(|i| {
                                    i.pointer
                                        .button_double_clicked(egui::PointerButton::Primary)
                                })
                            {
                                double_clicked_cat = true;
                            } else if pointer_released
                                && !self.dragging_window
                                && !self.dismiss_press_latch
                            {
                                clicked_cat = true;
                            }
                        }
                    }
                } else {
                    // ---------- 纯净桌面陪伴：默认仅展示进宝与柔和接地投影；窝/饭碗/水杯/毛线球按需柔和淡入 ----------
                    let cat_shadow_alpha = (1.0 - self.bed_alpha).clamp(0.0, 1.0);
                    if cat_shadow_alpha > 0.02 && office_head.is_none() && stage.window_perch.is_none() {
                        painter.rect_filled(
                            Rect::from_center_size(
                                Pos2::new(cat_win_x, stage.display_position()[1] as f32 + oy - 2.0),
                                Vec2::new(124.0, 14.0),
                            ),
                            7.0,
                            scale_color_alpha(
                                Color32::from_rgba_unmultiplied(54, 36, 20, 26),
                                cat_shadow_alpha,
                            ),
                        );
                    }

                    // 0. 按需浮现：编织猫窝底层（默认关闭，开启「睡觉时浮现小猫窝」且熟睡时淡入）
                    if self.bed_alpha > 0.01 {
                        painter.rect_filled(
                            Rect::from_center_size(
                                Pos2::new(bed_rect.center().x, bed_rect.max.y - 6.0),
                                Vec2::new(226.0, 18.0),
                            ),
                            9.0,
                            scale_color_alpha(
                                Color32::from_rgba_unmultiplied(54, 36, 20, 28),
                                self.bed_alpha,
                            ),
                        );
                        if let Some(tex) = &self.prop_tex[0] {
                            paint_subpixel_quad_alpha(painter, tex.id(), bed_rect, self.bed_alpha);
                        }
                        if bed_rect.intersects(stage_bounds) {
                            if let Some(arcs) = &self.prop_arcs {
                                prop_hits.push(PropHitBox {
                                    rect_px: rect_to_px(bed_rect, ppp),
                                    prop: Some(arcs[0].clone()),
                                });
                            }
                        }
                    }

                    // 饭碗阴影与命中区域；碗本体在猫咪之后绘制，避免被身体遮住。
                    if self.bowl_alpha > 0.01 {
                        painter.rect_filled(
                            Rect::from_center_size(
                                Pos2::new(bowl_rect.center().x, bowl_rect.max.y - 3.0),
                                Vec2::new(68.0, 10.0),
                            ),
                            5.0,
                            scale_color_alpha(
                                Color32::from_rgba_unmultiplied(54, 36, 20, 24),
                                self.bowl_alpha,
                            ),
                        );
                        if bowl_rect.intersects(stage_bounds) {
                            if let Some(arcs) = &self.prop_arcs {
                                prop_hits.push(PropHitBox {
                                    rect_px: rect_to_px(bowl_rect, ppp),
                                    prop: Some(arcs[1].clone()),
                                });
                            }
                        }
                    }

                    // 1b. 按需浮现：独立爪印陶瓷水碗接地投影（水碗本体置于猫前爪前景层，确保低头粉舌自然探入水面）
                    if self.water_alpha > 0.01 {
                        painter.rect_filled(
                            Rect::from_center_size(
                                Pos2::new(
                                    water_bowl_rect.center().x,
                                    water_bowl_rect.max.y - 2.5,
                                ),
                                Vec2::new(68.0, 10.0),
                            ),
                            5.0,
                            scale_color_alpha(
                                Color32::from_rgba_unmultiplied(54, 36, 20, 24),
                                self.water_alpha,
                            ),
                        );
                        if self.water_bowl_tex.is_none() {
                            let mug_hovered = self.water_alpha > 0.15
                                && cursor_in_window
                                    .is_some_and(|p| water_bowl_rect.expand(4.0).contains(p));
                            paint_ceramic_mug(
                                painter,
                                water_bowl_rect,
                                daily.water_cups,
                                settings.water_goal_cups,
                                stage.life_time as f32,
                                mug_hovered,
                                self.water_alpha,
                                ui_s,
                            );
                        }
                        if let Some(water) = &self.water_bowl_arc {
                            if water_bowl_rect.intersects(stage_bounds) {
                                prop_hits.push(PropHitBox {
                                    rect_px: rect_to_px(water_bowl_rect, ppp),
                                    prop: Some(water.clone()),
                                });
                            }
                        } else {
                            let hit_wb = water_bowl_rect.intersect(stage_bounds);
                            if hit_wb.is_positive() {
                                ui_rects_px.push(rect_to_px(hit_wb, ppp));
                            }
                        }
                    }

                    if let Some((activity, elapsed)) = self.prop_action_feedback {
                        // Only the highlight moves. The ball's position stays tied to paw contact.
                        let (rect, color) = if activity == Activity::Drink {
                            (water_bowl_rect, Color32::from_rgb(161, 219, 242))
                        } else {
                            (yarn_rect, Color32::from_rgb(246, 201, 140))
                        };
                        let progress = (elapsed / 0.66).clamp(0.0, 1.0);
                        let strength = (elapsed / 0.10).min(1.0) * (1.0 - progress).powi(2);
                        painter.add(egui::Shape::ellipse_stroke(
                            Pos2::new(rect.center().x, rect.max.y - 5.0),
                            Vec2::new(
                                rect.width() * 0.52 + progress * 11.0,
                                7.0 + progress * 5.0,
                            ),
                            Stroke::new(2.0_f32, scale_color_alpha(color, strength)),
                        ));
                    }

                    // 2. 玩耍时浮现的独立毛线球，不承担百宝袋的交互。
                    if self.yarn_alpha > 0.01 {
                        painter.rect_filled(
                            Rect::from_center_size(
                                Pos2::new(yarn_rect.center().x, yarn_rect.max.y - 2.0),
                                Vec2::new(36.0, 8.0),
                            ),
                            4.0,
                            scale_color_alpha(
                                Color32::from_rgba_unmultiplied(54, 36, 20, 26),
                                self.yarn_alpha,
                            ),
                        );
                        if let Some(tex) = &self.prop_tex[2] {
                            paint_subpixel_quad_alpha(
                                painter,
                                tex.id(),
                                yarn_rect,
                                self.yarn_alpha,
                            );
                        }
                        if yarn_rect.intersects(stage_bounds) {
                            if let Some(arcs) = &self.prop_arcs {
                                prop_hits.push(PropHitBox {
                                    rect_px: rect_to_px(yarn_rect, ppp),
                                    prop: Some(arcs[2].clone()),
                                });
                            }
                        }
                    }

                    // 外部拖拽文件靠近进宝时：直接在进宝周身浮现鼠尾草绿暂存接收光环
                    if hovered_files_count > 0 {
                        let halo_center =
                            Pos2::new(cat_win_x, stage.behavior.y as f32 + oy - 68.0);
                        painter.circle_filled(
                            halo_center,
                            68.0,
                            Color32::from_rgba_unmultiplied(108, 146, 102, 44),
                        );
                        painter.circle_stroke(halo_center, 68.0, Stroke::new(1.8_f32, SAGE));
                        let tip = painter.layout_no_wrap(
                            "松手交给进宝暂存".to_string(),
                            tfont(Surface::Stage, TypeRole::Headline, ui_s),
                            CREAM_CARD,
                        );
                        let tip_size = tip.size() + Vec2::new(18.0 * ui_s, 7.0 * ui_s);
                        let half_w = tip_size.x * 0.5;
                        let half_h = tip_size.y * 0.5;
                        let pill = Rect::from_center_size(
                            Pos2::new(
                                safe_clamp_f32(
                                    halo_center.x,
                                    half_w + 8.0,
                                    stage_w - half_w - 8.0,
                                ),
                                (halo_center.y - 74.0 - half_h).max(half_h + 6.0),
                            ),
                            tip_size,
                        );
                        let r_rad = tip_size.y * 0.5;
                        soft_card_shadow(painter, pill, r_rad);
                        painter.rect_filled(pill, r_rad, SAGE);
                        paint_crisp_galley(
                            painter,
                            pill.center() - tip.size() * 0.5,
                            tip,
                            CREAM_CARD,
                        );
                    }

                    // ---------- 进宝本体 320×320 预乘纹理（支持时间敏感事件脚底锚定轻强调缩放，绝不修改保存坐标或命中掩码） ----------
                    let mut painted_cat_rect = cat_rect;
                    if let Some(tex) = &self.cat_tex {
                        let can_emphasize = office_head.is_none() && stage.window_perch.is_none() && stage.bag_chase.is_none()
                            && settings.paw_emphasis_enabled
                            && !settings.paw_reduce_motion
                            && !self.dragging_window
                            && !cat_clip.is_some_and(|(clip, _)| {
                                matches!(clip, "drink" | "eat" | "play" | "sit-to-play")
                            })
                            && cat_rect.min.y >= 24.0;
                        if !can_emphasize {
                            self.emphasis_timer_secs = 0.0;
                        }
                        let draw_rect = if let Some(head) = office_head {
                            head.rect
                        } else if can_emphasize && self.emphasis_timer_secs > 0.0 {
                            let progress =
                                (1.0 - self.emphasis_timer_secs / 1.65).clamp(0.0, 1.0);
                            let bump = (progress * std::f32::consts::PI).sin().powf(0.85);
                            let scale = 1.0 + 0.16 * bump;
                            let foot = Pos2::new(cat_rect.center().x, cat_rect.max.y);
                            let sz = cat_rect.size() * scale;
                            Rect::from_min_max(
                                Pos2::new(foot.x - sz.x * 0.5, foot.y - sz.y),
                                Pos2::new(foot.x + sz.x * 0.5, foot.y),
                            )
                        } else {
                            cat_rect
                        };
                        if self.emphasis_timer_secs > 0.0 {
                            self.emphasis_timer_secs =
                                (self.emphasis_timer_secs - dt_anim).max(0.0);
                            *peek_animating = true;
                        }
                        painted_cat_rect = draw_rect;
                        paw_cat_mask_rect = draw_rect;
                        if let Some(head) = office_head {
                            hit_cat_rect = draw_rect;
                            hit_cat_mask = head.mask.clone();
                            visible_cat_rect = hit_cat_mask.opaque_bounds_uv().map_or(
                                head.clip(),
                                |(u0, v0, u1, v1)| {
                                    Rect::from_min_max(
                                        draw_rect.min
                                            + Vec2::new(
                                                u0 * draw_rect.width(),
                                                v0 * draw_rect.height(),
                                            ),
                                        draw_rect.min
                                            + Vec2::new(
                                                u1 * draw_rect.width(),
                                                v1 * draw_rect.height(),
                                            ),
                                    )
                                },
                            );
                            head.paint(painter, tex.id());
                        } else {
                            paint_subpixel_quad(painter, tex.id(), draw_rect);
                        }
                    }

                    // 饭碗放在前景，低头时猫嘴落在碗口而非身体遮住碗。
                    if self.bowl_alpha > 0.01 {
                        if let Some(tex) = &self.prop_tex[1] {
                            paint_subpixel_quad_alpha(
                                painter,
                                tex.id(),
                                bowl_rect,
                                self.bowl_alpha,
                            );
                        }
                        // 只将正在接触食物的嘴部放回碗口内，保留碗前缘遮挡。
                        let biting = cat_clip.is_some_and(|(clip, frame)| {
                            clip == "eat"
                                && food_contact.map_or(frame == 3, |c| c.frames.contains(&frame))
                        });
                        if biting {
                            if let Some(tex) = &self.cat_tex {
                                let opening = Rect::from_min_max(
                                    bowl_rect.min,
                                    Pos2::new(
                                        bowl_rect.max.x,
                                        bowl_rect.min.y + bowl_rect.height() * 0.49,
                                    ),
                                );
                                paint_muzzle_in_opening(
                                    painter,
                                    tex.id(),
                                    painted_cat_rect,
                                    opening,
                                    Rect::from_center_size(
                                        food_contact.map_or(Pos2::new(167.6, 229.2), |c| {
                                            Pos2::new(c.mouth[0], c.mouth[1])
                                        }),
                                        Vec2::new(18.4, 12.0),
                                    ),
                                    self.bowl_alpha,
                                );
                            }
                        }
                    }

                    // ---------- 独立爪印陶瓷水碗前景层 ----------
                    if self.water_alpha > 0.01 {
                        if let Some(wb_tex) = &self.water_bowl_tex {
                            paint_subpixel_quad_alpha(
                                painter,
                                wb_tex.id(),
                                water_bowl_rect,
                                self.water_alpha,
                            );
                            let lapping = cat_clip.is_some_and(|(clip, frame)| {
                                clip == "drink"
                                    && water_contact.map_or(matches!(frame, 3 | 4 | 6 | 8), |c| {
                                        c.frames.contains(&frame)
                                    })
                            });
                            if lapping {
                                let opening = water_surface_rect(water_bowl_rect);
                                let contact = water_contact.map_or(Pos2::new(113.5, 229.0), |c| {
                                    Pos2::new(c.mouth[0], c.mouth[1])
                                });
                                let muzzle = if water_contact.is_some() {
                                    contact
                                } else {
                                    Pos2::new(113.5, 227.0)
                                };
                                if let Some(tex) = &self.cat_tex {
                                    paint_muzzle_in_opening(
                                        painter,
                                        tex.id(),
                                        painted_cat_rect,
                                        opening,
                                        Rect::from_center_size(muzzle, Vec2::new(15.0, 13.0)),
                                        self.water_alpha,
                                    );
                                }
                                let wave = ((stage.life_time as f32 * 8.5).sin() * 0.5 + 0.5)
                                    * self.water_alpha;
                                let ripple_c = Pos2::new(
                                    painted_cat_rect.min.x
                                        + painted_cat_rect.width() * (contact.x / 256.0),
                                    painted_cat_rect.min.y
                                        + painted_cat_rect.height() * (contact.y / 256.0),
                                );
                                painter
                                    .with_clip_rect(painter.clip_rect().intersect(opening))
                                    .rect_stroke(
                                        Rect::from_center_size(
                                            ripple_c,
                                            Vec2::new(13.0 + wave * 9.0, 3.0 + wave * 2.0),
                                        ),
                                        3.0,
                                        Stroke::new(
                                            1.0_f32,
                                            scale_color_alpha(
                                                Color32::from_rgba_unmultiplied(
                                                    245, 252, 255, 165,
                                                ),
                                                1.0 - wave * 0.55,
                                            ),
                                        ),
                                        StrokeKind::Inside,
                                    );
                            }
                        }
                    }

                    // ---------- 猫窝前缘贝塞尔遮挡层（仅在猫窝可见且进宝处于猫窝区域时叠加） ----------
                    if self.bed_alpha > 0.01 && !compact && stage.behavior.x < 305.0 {
                        if let Some(tex) = &self.prop_tex[0] {
                            paint_bed_front_rim_mesh(painter, tex.id(), bed_rect, self.bed_alpha);
                        }
                    }

                    // ---------- 悬停检测与纯净桌面交互（无底部浮窗胶囊栏，保持柔和影子与猫爪软垫） ----------
                    let near_cat_raw = cursor_in_window.is_some_and(|p| {
                        match office_scene.zip(office_head) {
                            Some((desk, head)) => self
                                .office_desk
                                .hit_cat_stage_point(desk, head, stage, p)
                                .is_some(),
                            None => stage.near_cat([(p.x - ox) as f64, (p.y - oy) as f64]).0,
                        }
                    });
                    let hover_suppressed = self.wheel_zoom_blocks_hover(ctx)
                        || (self.suppress_hover_ui && !has_active_drawer)
                        || (!self.hide_beside_paw
                            && (self.paw_panel.open
                                || self.paw_panel.contains_pointer(cursor_in_window)));
                    let near_cat = near_cat_raw && !hover_suppressed;
                    near_cat_for_paw = near_cat;

                    let ground_in_win = ground_in_win_desktop;
                    if let Some(desk) = office_scene {
                        let head_takes_priority = cursor_in_window.is_some_and(|point| {
                            office_head.is_some_and(|head| {
                                head.over_desk() && head.stage_point(stage, point).is_some()
                            })
                        });
                        let over_keyboard = !head_takes_priority
                            && cursor_in_window.is_some_and(|point| desk.keyboard_contains(point));
                        let over_mouse = !head_takes_priority
                            && cursor_in_window.is_some_and(|point| desk.mouse_contains(point));
                        let keyboard = ui.interact(
                            desk.keyboard,
                            ui.id().with("office-keyboard"),
                            if over_keyboard {
                                Sense::click()
                            } else {
                                Sense::hover()
                            },
                        );
                        let mouse = ui.interact(
                            desk.mouse,
                            ui.id().with("office-mouse"),
                            if over_mouse {
                                Sense::click()
                            } else {
                                Sense::hover()
                            },
                        );
                        keyboard.widget_info(|| {
                            egui::WidgetInfo::labeled(
                                egui::WidgetType::Button,
                                true,
                                "办公键盘，打开桌宠互动",
                            )
                        });
                        mouse.widget_info(|| {
                            egui::WidgetInfo::labeled(
                                egui::WidgetType::Button,
                                true,
                                "办公鼠标，打开桌宠互动",
                            )
                        });
                        self.office_desk.paint(
                            painter,
                            desk,
                            stage,
                            settings,
                            keyboard.hovered() && over_keyboard,
                        );
                        let [keyboard_mask, mouse_mask] = self.office_desk.hit_masks(desk);
                        prop_hits.extend([
                            PropHitBox {
                                rect_px: rect_to_px(desk.keyboard, ppp),
                                prop: Some(keyboard_mask),
                            },
                            PropHitBox {
                                rect_px: rect_to_px(desk.mouse, ppp),
                                prop: Some(mouse_mask),
                            },
                        ]);
                        paw_avoid_rects.extend([desk.keyboard, desk.mouse]);
                        let kb_clicked = over_keyboard
                            && keyboard.on_hover_cursor(CursorIcon::PointingHand).clicked();
                        let mouse_clicked = over_mouse
                            && mouse.on_hover_cursor(CursorIcon::PointingHand).clicked();
                        if !self.dragging_window
                            && !self.dismiss_press_latch
                            && (kb_clicked
                                || mouse_clicked
                                || ((over_keyboard || over_mouse) && secondary_clicked))
                        {
                            clicked_prop = Some(ActiveDrawer::Bed);
                        }
                    }
                    if has_active_drawer {
                        drawer_anchor_bar = Some(Rect::from_center_size(
                            Pos2::new(cat_win_x, ground_in_win + 8.0),
                            Vec2::new(220.0, 14.0),
                        ));
                    }
                    over_dock_or_prop = cursor_in_window.is_some_and(|cpos| {
                        office_scene.zip(office_head).is_some_and(|(desk, head)| {
                            self.office_desk.desk_blocks_point(desk, head, stage, cpos)
                        }) || (self.water_alpha > 0.25
                            && water_bowl_rect.expand(3.0).contains(cpos))
                            || (self.bowl_alpha > 0.25 && bowl_rect.expand(4.0).contains(cpos))
                            || (self.bed_alpha > 0.25 && bed_rect.contains(cpos) && !near_cat_raw)
                    });

                    // ---------- 番茄专注倒计时呼吸徽章 ----------
                    if let Some(remaining) = pomo.remaining_seconds() {
                        let is_break = pomo.is_break();
                        let is_paused = pomo.is_paused();
                        let mins = remaining / 60;
                        let secs = remaining % 60;
                        let label = if is_paused {
                            format!("暂停 {:02}:{:02}", mins, secs)
                        } else if is_break {
                            format!("休息 {:02}:{:02}", mins, secs)
                        } else {
                            format!("专注 {:02}:{:02}", mins, secs)
                        };
                        let g = painter.layout_no_wrap(
                            label,
                            tfont(Surface::Stage, TypeRole::Headline, ui_s),
                            CREAM_CARD,
                        );
                        let pill_size = g.size() + Vec2::new(18.0 * ui_s, 7.0 * ui_s);
                        let half_w = pill_size.x * 0.5;
                        let half_h = pill_size.y * 0.5;
                        let pomo_y = cat_rect.max.y - 20.0;
                        let anchor = Pos2::new(
                            safe_clamp_f32(cat_win_x, half_w + 8.0, stage_w - half_w - 8.0),
                            safe_clamp_f32(pomo_y, half_h + 6.0, stage_h - half_h - 6.0),
                        );
                        let pill = Rect::from_center_size(anchor, pill_size);
                        let r_rad = pill_size.y * 0.5;
                        soft_card_shadow(painter, pill, r_rad);
                        painter.rect_filled(pill, r_rad, if is_break { SAGE } else { CARAMEL });
                        paint_crisp_galley(painter, pill.center() - g.size() * 0.5, g, CREAM_CARD);
                        ui_rects_px.push(rect_to_px(pill, ppp));
                    }

                    // ---------- 悬停在进宝身上时：猫耳上方高清晰度状态胶囊（留出猫耳上方空间） ----------
                    if near_cat
                        && office_scene.is_none()
                        && !has_active_drawer
                        && !has_bubble
                        && !has_pet_items
                        && !self.dragging_window
                    {
                        let cap = stage.caption_text(music_title);
                        let pad_x = 22.0 * ui_s;
                        let pad_y = 9.0 * ui_s;
                        let max_text_w = (stage_w - pad_x - 16.0).max(1.0);
                        let cap_font = tfont(Surface::Stage, TypeRole::Headline, ui_s);
                        let g = painter.layout(cap, cap_font, skin.text_primary, max_text_w);
                        let pill_size = g.size() + Vec2::new(pad_x, pad_y);
                        let half_w = pill_size.x * 0.5;
                        let half_h = pill_size.y * 0.5;
                        let r_rad = half_h;
                        let top_v = stage.current_mask.top_opaque_v().unwrap_or(0.24);
                        let ear_top_y = cat_rect.min.y + top_v * cat_rect.height();
                        let raw_head_x =
                            cat_rect.min.x + stage.current_pose_face_u() * cat_rect.width();
                        let cap_center = Pos2::new(
                            safe_clamp_f32(raw_head_x, half_w + 8.0, stage_w - half_w - 8.0),
                            (ear_top_y - 10.0 * ui_s - half_h).max(half_h + 6.0),
                        );
                        let cap_rect = Rect::from_center_size(cap_center, pill_size);
                        visual_extra_rects_px.push(rect_to_px(cap_rect.expand(10.0), ppp));
                        soft_card_shadow(painter, cap_rect, r_rad);
                        painter.rect_filled(cap_rect, r_rad, skin.bubble_surface);
                        painter.rect_stroke(
                            cap_rect,
                            r_rad,
                            Stroke::new(0.9 * ui_s, skin.bubble_border),
                            StrokeKind::Inside,
                        );
                        paint_crisp_galley(
                            painter,
                            cap_rect.center() - g.size() * 0.5,
                            g,
                            skin.text_primary,
                        );
                    }

                    // ---------- 采集按需浮现道具与进宝的点击 / 双击 / 右键手势 ----------
                    if let Some(cpos) = cursor_in_window {
                        let over_open_ui = office_scene.zip(office_head).is_some_and(|(desk, head)| {
                            self.office_desk.desk_blocks_point(desk, head, stage, cpos)
                        }) || ui_rects_px.iter().any(|&(l, t, r, b)| {
                            let px = (cpos.x * ppp).round() as i32;
                            let py = (cpos.y * ppp).round() as i32;
                            px >= l && px < r && py >= t && py < b
                        });

                        if pointer_released && !self.dragging_window && !self.dismiss_press_latch {
                            if (self.water_alpha > 0.25
                                && water_bowl_rect.expand(3.0).contains(cpos))
                                || (self.bowl_alpha > 0.25 && bowl_rect.expand(4.0).contains(cpos))
                            {
                                clicked_prop = Some(ActiveDrawer::Bowl);
                            } else if self.bed_alpha > 0.25
                                && bed_rect.contains(cpos)
                                && !near_cat_raw
                            {
                                clicked_prop = Some(ActiveDrawer::Bed);
                            }
                        }

                        if near_cat_raw && !over_open_ui {
                            if secondary_clicked && !self.dismiss_press_latch {
                                clicked_prop = Some(ActiveDrawer::Bed);
                            }
                            if !self.dismiss_press_latch
                                && ctx.input(|i| {
                                    i.pointer
                                        .button_double_clicked(egui::PointerButton::Primary)
                                })
                            {
                                double_clicked_cat = true;
                            } else if pointer_released
                                && !self.dragging_window
                                && !self.dismiss_press_latch
                            {
                                clicked_cat = true;
                            }
                        }
                    }

                    // ---------- 暖色顺毛猫爪掌心光标（无点击靠近猫身且不在控件热区上时替代系统箭头） ----------
                    if stage.hand_visible
                        && !hover_suppressed
                        && !self.dragging_window
                        && !has_active_drawer
                        && (self.hide_beside_paw
                            || (!self.paw_panel.open
                                && !self.paw_panel.contains_pointer(cursor_in_window)))
                    {
                        ctx.set_cursor_icon(CursorIcon::None);
                        let hp = if let Some(head) = office_head {
                            let u = ((stage.hand_point[0] - (stage.behavior.x - 160.0)) / 320.0)
                                as f32;
                            let v = ((stage.hand_point[1] - (stage.behavior.y - 300.0)) / 320.0)
                                as f32;
                            Pos2::new(
                                head.rect.min.x + u * head.rect.width(),
                                head.rect.min.y + v * head.rect.height(),
                            )
                        } else {
                            Pos2::new(
                                stage.hand_point[0] as f32 + ox,
                                stage.hand_point[1] as f32 + oy,
                            )
                        };
                        visual_extra_rects_px.push(rect_to_px(
                            Rect::from_center_size(hp, Vec2::splat(34.0)),
                            ppp,
                        ));
                        painter.circle_filled(
                            hp,
                            15.0,
                            Color32::from_rgba_unmultiplied(255, 248, 238, 225),
                        );
                        painter.circle_stroke(hp, 15.0, Stroke::new(1.3_f32, CARAMEL));
                        paint_paw_icon(painter, hp, 1.35, CARAMEL);
                    }
                }
            });

        StageCanvasOutput {
            hit_cat_rect,
            hit_cat_mask,
            visual_extra_rects_px,
            paw_cat_mask_rect,
            dock_paw_anchor,
            visible_cat_rect,
            clicked_prop,
            clicked_cat,
            double_clicked_cat,
            over_dock_or_prop,
            drawer_anchor_bar,
            near_cat_for_paw,
        }
    }
}

const WATER_SURFACE_Y: f32 = 0.22;

pub(super) fn placed_prop_world_rects(
    stage: &StageEvaluator,
    compact: bool,
) -> (Rect, Rect, Rect, Rect) {
    let (mut bed, mut food, mut water, mut yarn) = stationary_prop_rects(compact, stage.ball_x);
    let legacy_food = if compact { 140.0 } else { EAT_STATION_X };
    let legacy_water = if compact { 140.0 } else { WATER_STATION_X };
    let landmarks = &stage.atlas.landmarks;
    if let Some(contact) = landmarks.bowl_contact("eat") {
        food = align_bowl_to_mouth(food, compact, legacy_food as f32, contact.mouth, 0.245);
    }
    if let Some(contact) = landmarks.bowl_contact("drink") {
        water = align_bowl_to_mouth(
            water,
            compact,
            legacy_water as f32,
            contact.mouth,
            WATER_SURFACE_Y,
        );
    }
    if !compact {
        // The old canvas supplies the prop dimensions and contact offsets. Translate
        // them afterwards so a real desktop station is not clamped to its virtual width.
        bed = bed.translate(Vec2::new(
            (stage.behavior.prop_station_x(Activity::BedSleep)
                - crate::pet::behavior::BED_STATION_X) as f32,
            0.0,
        ));
        food = food.translate(Vec2::new(
            (stage.behavior.prop_station_x(Activity::Eat) - legacy_food) as f32,
            0.0,
        ));
        water = water.translate(Vec2::new(
            (stage.behavior.prop_station_x(Activity::Drink) - legacy_water) as f32,
            0.0,
        ));
        yarn = Rect::from_center_size(Pos2::new(stage.ball_x as f32, yarn.center().y), yarn.size());
    }
    (bed, food, water, yarn)
}

fn align_bowl_to_mouth(
    bowl: Rect,
    compact: bool,
    station_x: f32,
    mouth: [f32; 2],
    opening_y: f32,
) -> Rect {
    let (stage_width, offset_x) = if compact {
        (COMPACT_STAGE_W, COMPACT_X_OFFSET)
    } else {
        (FULL_STAGE_W, 0.0)
    };
    let mouth_x = station_x + offset_x - 160.0 + mouth[0] * (320.0 / 256.0);
    let mouth_y = STAGE_Y_OFFSET + 286.0 - 300.0 + mouth[1] * (320.0 / 256.0);
    let left = safe_clamp_f32(
        mouth_x - bowl.width() * 0.5,
        0.0,
        stage_width - bowl.width(),
    );
    let top = mouth_y - bowl.height() * opening_y;
    Rect::from_min_size(Pos2::new(left, top), bowl.size())
}

pub(super) fn water_surface_rect(bowl: Rect) -> Rect {
    Rect::from_center_size(
        Pos2::new(bowl.center().x, bowl.min.y + bowl.height() * WATER_SURFACE_Y),
        Vec2::new(bowl.width() * 0.72, bowl.height() * 0.24),
    )
}
