//! 猫旁软垫的轮廓避让与展开位置。

use super::*;

pub(super) fn compute_beside_paw_center(
    input: &PawDesktopInput<'_>,
    layout: Option<&DesktopPawLayout>,
    paw_size: f32,
    anchor: Pos2,
    previous: Option<Pos2>,
) -> Option<Pos2> {
    // Reserve the hit rect, painted decorations, and the physical-pixel rounding margin.
    let radius = paw_size * 0.5 + 6.0;
    let clearance = radius + 2.0 + 1.0 / input.ppp.max(0.5);
    let safe = input.stage_bounds.shrink(radius + 1.0);
    if !safe.is_positive() {
        return None;
    }

    let scale = input.ui_s.sqrt().min(1.12);
    // Leave room for the tail throughout the approach, before it reaches the edge.
    let use_inside = input.docked.is_none()
        && (input.approaching_right_edge || layout.is_some_and(|l| l.paw_side == PawPanelPlacement::Left));
    let (left, right, y) = match input.docked {
        Some(dock) => (
            47.0 + clearance,
            47.0 + clearance,
            anchor.y + if dock == EdgeDock::Bottom { 14.0 } else { 51.0 },
        ),
        None => (
            if input.roll_clearance || use_inside { 149.0 } else { 104.0 * scale },
            if input.roll_clearance { 149.0 } else { 116.0 * scale },
            anchor.y - paw_size * 0.42,
        ),
    };
    // The work-area side takes priority as soon as the cat needs the inward space.
    let prefer_left = use_inside
        || previous.map_or(input.docked == Some(EdgeDock::Right), |p| p.x < anchor.x);
    let cat_top = input.cat_mask_rect.min.y
        + input.cat_mask.top_opaque_v().unwrap_or(0.0) * input.cat_mask_rect.height();
    let obstacle_pad = radius + 4.0;

    for on_left in [prefer_left, !prefer_left] {
        let nominal = Pos2::new(anchor.x + if on_left { -left } else { right }, y);
        let previous_on_side = previous.filter(|p| (p.x < anchor.x) == on_left);
        let mut origin = previous_on_side.unwrap_or(nominal);
        let keep_height = use_inside && on_left;
        if keep_height {
            origin.y = previous.map_or(origin.y, |p| p.y);
        }
        if input.docked.is_none() {
            // Make room before the wide roll frames arrive. Move back gently after settling.
            let speed = if input.roll_clearance { 192.0 } else if input.cat_at_rest { 36.0 } else { 0.0 };
            let step = (speed * input.dt_anim).min(4.0);
            let toward = nominal - origin;
            if toward.length_sq() > 0.0 {
                origin += toward.normalized() * toward.length().min(step);
            }
        }
        let origin = origin.clamp(safe.min, safe.max);
        // Keep the previous relative point if safe. If the silhouette grows into it,
        // try the nearest position on the same side before considering a side change.
        let y_candidates = [origin.y, nominal.y]
            .into_iter()
            .chain((1..=10).flat_map(|step| {
                let dy = step as f32 * 6.0;
                [origin.y + dy, origin.y - dy]
            }))
            .chain([cat_top - clearance - 3.0]);
        let mut best: Option<(f32, Pos2)> = None;
        for row in y_candidates {
            let row = row.clamp(safe.min.y, safe.max.y);
            let dy_sq = (row - origin.y).powi(2);
            if best.is_some_and(|(distance, _)| distance <= dy_sq) {
                continue;
            }
            let silhouette = mask_horizontal_bounds_in_y_band(
                input.cat_mask, input.cat_mask_rect, row - clearance, row + clearance,
            );
            let (min_x, max_x) = if on_left {
                let edge = silhouette.map_or(anchor.x, |(min, _)| min.min(anchor.x));
                (safe.min.x, safe.max.x.min(edge - clearance))
            } else {
                let edge = silhouette.map_or(anchor.x, |(_, max)| max.max(anchor.x));
                (safe.min.x.max(edge + clearance), safe.max.x)
            };
            if min_x > max_x {
                continue;
            }
            let active_obstacles = || input.paw_avoid_rects.iter().filter(|rect| {
                row > rect.min.y - obstacle_pad && row < rect.max.y + obstacle_pad
            });
            // Keep a small return margin so neighboring animation frames cannot
            // pull the paw inward and push it back out on every other frame.
            let return_gap = 5.0;
            let approach_x = previous_on_side.map_or(origin.x, |prev| {
                if on_left {
                    origin.x.min((max_x - return_gap).max(prev.x))
                } else {
                    origin.x.max((min_x + return_gap).min(prev.x))
                }
            });
            let x_candidates = std::iter::once(approach_x).chain(active_obstacles().flat_map(|rect| {
                [rect.min.x - obstacle_pad, rect.max.x + obstacle_pad]
            }));
            for x in x_candidates {
                let x = x.clamp(min_x, max_x);
                if active_obstacles().any(|rect| {
                    x > rect.min.x - obstacle_pad && x < rect.max.x + obstacle_pad
                }) {
                    continue;
                }
                let distance = dy_sq + (x - origin.x).powi(2);
                if distance <= f32::EPSILON {
                    return Some(Pos2::new(x, row));
                }
                if best.is_none_or(|(old_distance, _)| distance < old_distance) {
                    best = Some((distance, Pos2::new(x, row)));
                }
            }
            // Prefer a lateral shift at the right edge when the tail grows into this row.
            if keep_height && dy_sq == 0.0 {
                if let Some((_, center)) = best {
                    return Some(center);
                }
            }
        }
        if let Some((_, center)) = best {
            return Some(center);
        }
    }
    None
}

fn mask_horizontal_bounds_in_y_band(
    mask: &AlphaMask128,
    cat_rect: Rect,
    y_lo: f32,
    y_hi: f32,
) -> Option<(f32, f32)> {
    if !cat_rect.is_positive() || y_hi < cat_rect.min.y || y_lo > cat_rect.max.y {
        return None;
    }
    let v_lo = ((y_lo - cat_rect.min.y) / cat_rect.height()).clamp(0.0, 1.0);
    let v_hi = ((y_hi - cat_rect.min.y) / cat_rect.height()).clamp(0.0, 1.0);
    let my_lo = (v_lo * 128.0).round().min(127.0) as usize;
    let my_hi = (v_hi * 128.0).round().min(127.0) as usize;

    let mut min_x = 128usize;
    let mut max_x = 0usize;
    for my in my_lo..=my_hi {
        let w0 = mask.bits[my * 2];
        let w1 = mask.bits[my * 2 + 1];
        if w0 == 0 && w1 == 0 {
            continue;
        }
        let row_min_x = if w0 != 0 {
            w0.trailing_zeros() as usize
        } else {
            64 + w1.trailing_zeros() as usize
        };
        let row_max_x = if w1 != 0 {
            127 - w1.leading_zeros() as usize
        } else {
            63 - w0.leading_zeros() as usize
        };
        min_x = min_x.min(row_min_x);
        max_x = max_x.max(row_max_x);
    }
    (min_x <= max_x).then(|| {
        let to_window = |cell: f32| cat_rect.min.x + cell * cat_rect.width() / 128.0;
        (to_window(min_x as f32 - 0.5), to_window(max_x as f32 + 0.5))
    })
}

#[allow(clippy::too_many_arguments)]
pub(super) fn choose_beside_panel_placement(
    stage_bounds: Rect,
    cat_rect: Rect,
    visible_cat_rect: Rect,
    paw_rect: Rect,
    layout: Option<&DesktopPawLayout>,
    cam_shift: Vec2,
    panel_w: f32,
    panel_h: f32,
) -> (Pos2, egui::Align2) {
    let margin = 6.0;
    if let Some(l) = layout {
        let wr = l.panel_rect_world.translate(-cam_shift);
        if wr.is_positive() {
            let x = wr.min.x.clamp(
                stage_bounds.min.x + margin,
                (stage_bounds.max.x - panel_w - margin).max(stage_bounds.min.x + margin),
            );
            let y = wr.min.y.clamp(
                stage_bounds.min.y + margin,
                (stage_bounds.max.y - panel_h - margin).max(stage_bounds.min.y + margin),
            );
            return (Pos2::new(x, y), egui::Align2::LEFT_TOP);
        }
    }

    let cat_body = visible_cat_rect.intersect(cat_rect);
    let right_anchor_x = if paw_rect.center().x >= cat_body.center().x {
        (paw_rect.right() + 8.0).max(cat_body.center().x + 98.0)
    } else {
        cat_body.center().x + 98.0
    };
    let left_anchor_x = if paw_rect.center().x < cat_body.center().x {
        (paw_rect.left() - 8.0).min(cat_body.center().x - 94.0)
    } else {
        cat_body.center().x - 94.0
    };
    let right_space = stage_bounds.max.x - right_anchor_x - margin;
    let left_space = left_anchor_x - stage_bounds.min.x - margin;
    let side_y = (paw_rect.center().y + 12.0).clamp(
        (stage_bounds.min.y + panel_h + margin).min(stage_bounds.max.y - margin),
        (stage_bounds.max.y - margin).max(stage_bounds.min.y + margin),
    );

    if right_space >= panel_w {
        let x = right_anchor_x.min(stage_bounds.max.x - panel_w - margin);
        return (Pos2::new(x, side_y), egui::Align2::LEFT_BOTTOM);
    }
    if left_space >= panel_w {
        let x = left_anchor_x.max(stage_bounds.min.x + panel_w + margin);
        return (Pos2::new(x, side_y), egui::Align2::RIGHT_BOTTOM);
    }

    let cx = paw_rect.center().x.clamp(
        stage_bounds.min.x + panel_w * 0.5 + margin,
        (stage_bounds.max.x - panel_w * 0.5 - margin).max(stage_bounds.min.x + panel_w * 0.5 + margin),
    );
    let above_y = (cat_rect.min.y + 52.0).clamp(
        (stage_bounds.min.y + panel_h + margin).min(stage_bounds.max.y - margin),
        (stage_bounds.max.y - margin).max(stage_bounds.min.y + margin),
    );
    (Pos2::new(cx, above_y), egui::Align2::CENTER_BOTTOM)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn beside_paw_stays_stable_during_pose_changes_and_at_the_right_edge() {
        let settings = Settings::default();
        let mut daily = DailyState::default();
        let weather = WeatherPairSnapshot::default();
        let clipboard = SafeClipboardService::start(false, || {});
        let anchor = Pos2::new(210.0, 250.0);
        let cat_rect = Rect::from_min_size(Pos2::new(50.0, 0.0), Vec2::splat(320.0));
        let silhouette = |left: usize, right: usize| {
            let mut mask = AlphaMask128::default();
            for row in 0..128 {
                for col in left..=right {
                    mask.bits[row * 2 + col / 64] |= 1 << (col % 64);
                }
            }
            mask
        };
        let narrow = silhouette(23, 105);
        let wide = silhouette(22, 106);
        let mut low_tail = wide.clone();
        for row in 103..128 {
            for col in 4..22 {
                low_tail.bits[row * 2] |= 1 << col;
            }
        }
        let mut input = PawDesktopInput {
            now: Local::now(),
            settings: &settings,
            daily: &mut daily,
            pomo: Pomodoro::Idle,
            sedentary_secs: 0.0,
            weather: &weather,
            clip_svc: &clipboard,
            recent_otps: &[],
            media: None,
            lyrics: None,
            calendar: None,
            unreads: &[],
            active_bubble_kind: None,
            floating_owns_paw: false,
            gesture_owns_click: false,
            stage_bounds: Rect::from_min_size(Pos2::ZERO, Vec2::new(480.0, 360.0)),
            cat_win_x: anchor.x,
            cat_world_x: anchor.x,
            cam_shift: Vec2::ZERO,
            cat_rect,
            visible_cat_rect: cat_rect,
            cat_mask_rect: cat_rect,
            cat_mask: &wide,
            dock_paw_anchor: None,
            roll_clearance: false,
            cat_at_rest: true,
            ground_in_win: anchor.y,
            docked: None,
            near_cat: false,
            paw_avoid_rects: &[],
            desktop_paw_layout: None,
            approaching_right_edge: false,
            work_area_px: None,
            ppp: 1.25,
            cursor_in_window: None,
            pointer_pressed: false,
            pointer_down: false,
            hover_suppressed: false,
            dt_anim: 1.0 / 60.0,
            life_time: 1.0,
            ui_s: 1.0,
        };

        for direction in [-1.0, 1.0] {
            let mut last = anchor + Vec2::new(134.0 * direction, -16.0);
            for frame in 0..120 {
                input.cat_mask = if frame % 2 == 0 { &wide } else { &narrow };
                let center = compute_beside_paw_center(&input, None, 38.0, anchor, Some(last))
                    .expect("The paw should have room on its original side");
                assert_eq!((center.x - anchor.x).signum(), direction);
                if frame >= 60 {
                    assert!(
                        last.distance(center) < 0.01,
                        "A one-cell silhouette change moved the paw from {last:?} to {center:?}",
                    );
                }
                last = center;
            }
        }

        input.stage_bounds.max.x = anchor.x + 162.0;
        input.cat_at_rest = false;
        input.cat_mask = &wide;
        for scale in [0.65, 1.0] {
            input.ppp = scale;
            input.ui_s = scale;
            let layout = crate::shell::native_stage::resolve_desktop_paw_layout(
                anchor.x,
                1920 - (162.0 * scale).round() as i32,
                800,
                scale,
                false,
                Vec2::ZERO,
                false,
                Vec2::ZERO,
                scale,
                (0, 0, 1920, 1040),
            );
            assert_eq!(layout.paw_side, PawPanelPlacement::Left);
            let outside = anchor + Vec2::new(124.0, -38.0 * 0.42);
            let mut previous = outside;
            for mask in [&wide, &low_tail, &wide] {
                input.cat_mask = mask;
                let center = compute_beside_paw_center(&input, Some(&layout), 38.0, anchor, Some(previous))
                    .expect("The paw should stay beside the body at the right edge");
                assert!(center.x < anchor.x, "The paw stayed outside at {scale}: {center:?}");
                assert!((center.y - outside.y).abs() < 0.01, "The paw jumped up to {center:?} at scale {scale}");
                let clearance = 25.0 + 2.0 + 1.0 / scale;
                let (cat_left, _) = mask_horizontal_bounds_in_y_band(
                    mask, cat_rect, center.y - clearance, center.y + clearance,
                ).unwrap();
                assert!(center.x + clearance <= cat_left + 0.01, "The paw overlaps the tail at scale {scale}");
                previous = center;
            }
        }
    }
}
