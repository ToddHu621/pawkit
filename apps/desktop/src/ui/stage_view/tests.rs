mod prop_alignment_tests {
    use super::super::*;
    use crate::config::AssetPaths;
    use crate::pet::behavior::{play_ball_home_x, PLAY_STATION_X};

    #[test]
    fn stow_ground_props_before_window_walk() {
        let mut renderer = StageRenderer::default();
        assert!(renderer.ground_props_stowed());
        renderer.bowl_alpha = 1.0;
        renderer.water_alpha = 0.7;
        renderer.yarn_alpha = 0.5;
        renderer.bowl_linger = 1.2;
        renderer.yarn_linger = 1.0;
        renderer.water_show_secs = 5.0;
        renderer.prop_action_feedback = Some((Activity::Drink, 0.1));

        assert!(renderer.stow_ground_props(1.0 / 60.0));
        assert!(!renderer.ground_props_stowed());
        assert!(renderer.bowl_alpha < 1.0 && renderer.water_alpha < 0.7 && renderer.yarn_alpha < 0.5);
        assert_eq!((renderer.bowl_linger, renderer.yarn_linger, renderer.water_show_secs), (0.0, 0.0, 0.0));
        assert!(renderer.prop_action_feedback.is_none());
        for _ in 0..40 { renderer.stow_ground_props(1.0 / 60.0); }
        assert!(renderer.ground_props_stowed());
        assert!(!renderer.stow_ground_props(1.0 / 60.0));
    }
    use crate::pet::jb6_book::{Jb6Atlas, PLAY_CONTACT_FRAME};

    #[test]
    fn meals_drinks_and_ball_play_stow_before_the_first_window_step() {
        use crate::config::Personality;
        use crate::pet::behavior::Behavior;
        use pawkit_pet::window_perch::WindowPerch;

        const DT: f64 = 1.0 / 60.0;
        let settings = Settings::default();
        let paths = AssetPaths::discover().unwrap();
        for (activity, clip, frame) in [
            (Activity::Eat, "eat", 3),
            (Activity::Drink, "drink", 4),
            (Activity::Play, "play", 4),
        ] {
            let mut behavior = Behavior::new(17, Personality::Gentle);
            behavior.automatic = false;
            let mut stage = StageEvaluator::new(Jb6Atlas::load(&paths).unwrap(), behavior);
            let mut renderer = StageRenderer::default();
            let render_props = |renderer: &mut StageRenderer, stage: &StageEvaluator| {
                renderer.update_prop_rects_and_alphas(
                    PropAlphaInput {
                        stage, settings: &settings, docked: None, compact: false,
                        stage_w: FULL_STAGE_W, oy: STAGE_Y_OFFSET, cam_shift: Vec2::ZERO,
                        cat_win_x: stage.display_position()[0] as f32, dt_anim: DT as f32,
                        active_drawer: None, is_water_bubble: false,
                    },
                    &mut false,
                );
            };

            if activity == Activity::Drink {
                stage.trigger_drink();
            } else {
                stage.behavior.request(activity);
            }
            for _ in 0..4800 {
                stage.step_frame(DT, None, false);
                render_props(&mut renderer, &stage);
                if stage.displayed_clip() == Some((clip, frame)) { break; }
            }
            assert_eq!(stage.displayed_clip(), Some((clip, frame)));
            let alpha = |view: &StageRenderer| match activity {
                Activity::Eat => view.bowl_alpha,
                Activity::Drink => view.water_alpha,
                Activity::Play => view.yarn_alpha,
                _ => unreachable!(),
            };
            assert!(alpha(&renderer) > 0.0, "{activity:?} needs a visible prop");

            let feet = stage.display_position();
            stage.behavior.prepare_for_window_perch();
            renderer.stowing_ground_props = true;
            for _ in 0..900 {
                let prev_alpha = alpha(&renderer);
                stage.step_frame(DT, None, false);
                render_props(&mut renderer, &stage);
                assert_eq!(stage.display_position(), feet, "{activity:?} moved before stowing");
                assert!(alpha(&renderer) <= prev_alpha);
                if stage.behavior.phase == Phase::Rest && stage.behavior.current == Activity::FrontSit
                    && renderer.ground_props_stowed() { break; }
            }
            assert!(renderer.ground_props_stowed());
            assert_eq!(stage.behavior.phase, Phase::Rest);
            assert_eq!(stage.behavior.current, Activity::FrontSit);
            assert_eq!(stage.displayed_clip(), Some(("frontsit", 0)));

            stage.window_perch = Some(WindowPerch::new([230.0, -85.0], false));
            for _ in 0..180 {
                stage.step_frame(DT, None, false);
                render_props(&mut renderer, &stage);
                assert!(renderer.ground_props_stowed(), "{activity:?} prop followed the cat");
                if (stage.display_position()[0] - feet[0]).abs() > 2.0 { break; }
            }
            assert!((stage.display_position()[0] - feet[0]).abs() > 2.0);
        }
    }


    #[test]
    fn props_match_the_cat_contact_points_in_both_stage_sizes() {
        let atlas = Jb6Atlas::load(&AssetPaths::discover().unwrap()).unwrap();
        for compact in [false, true] {
            let ox = if compact { COMPACT_X_OFFSET } else { 0.0 };
            let eat_x = if compact { 140.0 } else { EAT_STATION_X as f32 } + ox;
            let water_x = if compact { 140.0 } else { WATER_STATION_X as f32 } + ox;
            let ball_x = play_ball_home_x(compact);
            let (_, food, water, ball) = stationary_prop_rects(compact, ball_x);

            // 256×256 动作按 320×320 绘制。
            let cat_left = water_x - 160.0;
            let cat_top = 286.0 + STAGE_Y_OFFSET - 300.0;
            let surface = water_surface_rect(water);
            for frame in [3, 4, 6, 8] {
                let pixels = &atlas.clips["drink"].frames[frame].pixels;
                let tongue = (229 * 256 + 113) * 4;
                assert!(pixels[tongue] > pixels[tongue + 1] + 36);
                assert!(surface.contains(Pos2::new(
                    cat_left + 113.5 * 1.25,
                    cat_top + 229.0 * 1.25,
                )));
            }
            assert!((food.min.x - (eat_x + 21.0)).abs() < 0.01);
            assert!((food.min.y - (cat_top + 278.0)).abs() < 0.01);
            assert_eq!(food.size(), Vec2::new(72.0, 35.0));
            let (tongue_x, tongue_y) = (166, 230);
            let bite_frame = &atlas.clips["eat"].frames[3].pixels;
            let bite_pixel = (tongue_y * 256 + tongue_x) * 4;
            assert!(bite_frame[bite_pixel + 3] >= 170);
            assert!(bite_frame[bite_pixel].saturating_sub(bite_frame[bite_pixel + 1]) > 35);
            let tongue = Pos2::new(
                eat_x - 160.0 + (tongue_x as f32 + 0.5) * 1.25,
                cat_top + (tongue_y as f32 + 0.5) * 1.25,
            );
            let bowl_opening = Rect::from_min_max(
                food.min,
                Pos2::new(food.max.x, food.min.y + food.height() * 0.49),
            );
            assert!(bowl_opening.contains(tongue), "舔食画格的舌头应落在碗口内");
            assert!((ball.max.y - (286.0 + STAGE_Y_OFFSET)).abs() < 0.01);
            assert_eq!(ball.size(), Vec2::splat(PLAY_BALL_DIAMETER));

            let toy = &atlas.props[2];
            let play_x = if compact { 140.0 } else { PLAY_STATION_X as f32 } + ox;
            for frame in 0..=PLAY_CONTACT_FRAME {
                let cat = &atlas.clips["play"].frames[frame].pixels;
                let mut overlap = 0;
                for y in 201..240 {
                    for x in 195..217 {
                        let point = Pos2::new(
                            play_x - 160.0 + (x as f32 + 0.5) * 1.25,
                            cat_top + (y as f32 + 0.5) * 1.25,
                        );
                        if !ball.contains(point) || cat[(y * 256 + x) * 4 + 3] < 170 {
                            continue;
                        }
                        let bx = ((point.x - ball.min.x) / ball.width() * toy.width as f32) as usize;
                        let by = ((point.y - ball.min.y) / ball.height() * toy.height as f32) as usize;
                        if toy.rgba_premul[(by * toy.width + bx) * 4 + 3] >= 170 {
                            overlap += 1;
                        }
                    }
                }
                if frame == PLAY_CONTACT_FRAME {
                    assert!(overlap >= 6, "拨球帧的爪尖应确实碰到球，overlap={overlap}");
                } else {
                    assert_eq!(overlap, 0, "准备拨球画格 {frame} 的爪尖仍应留有间隙");
                }
            }
        }
    }
}

mod pet_reminder_tests {
    use super::super::*;
    use crate::config::{AssetPaths, PersistedReminder, PersistedReminderKind, Personality, ReminderRoute};
    use crate::pet::behavior::Behavior;
    use crate::pet::jb6_book::Jb6Atlas;

    #[test]
    fn pet_reminders_stay_clear_when_hovering_over_the_cat() {
        fn draws_text(shape: &egui::Shape, label: &str) -> bool {
            match shape {
                egui::Shape::Text(text) => text.galley.text() == label,
                egui::Shape::Vec(shapes) => shapes.iter().any(|shape| draws_text(shape, label)),
                _ => false,
            }
        }

        let mut behavior = Behavior::new(10, Personality::Gentle);
        behavior.current = Activity::Crouch;
        behavior.desired = Activity::Crouch;
        behavior.phase = Phase::Rest;
        behavior.x = 340.0;
        behavior.y = 286.0;
        let stage = StageEvaluator::new(
            Jb6Atlas::load(&AssetPaths::discover().unwrap()).unwrap(),
            behavior,
        );
        let cat_point = (110..280)
            .step_by(6)
            .flat_map(|y| (240..435).step_by(6).map(move |x| [x as f64, y as f64]))
            .find(|point| stage.near_cat(*point).0)
            .expect("A visible point on the crouching cat");
        let label = stage.caption_text(None);
        let now = Local::now();
        let weather = WeatherPairSnapshot::default();
        let clipboard = SafeClipboardService::start(false, || {});
        let mail = MailStatusSnapshot::default();

        for scale in [0.65, 1.0, 1.25] {
            let ctx = egui::Context::default();
            crate::ui::theme::install_fonts_and_theme(&ctx);
            let mut settings = Settings::default();
            settings.stage_scale = scale;
            settings.reminder_routing.health = Some(ReminderRoute::Pet);
            let mut renderer = StageRenderer::default();
            renderer.hide_beside_paw = true;
            renderer.pet_reminder_surfaces = Some((true, false));
            renderer.viewport = Some(StageViewport::for_desktop(340.0, false, scale, false));
            let viewport = renderer.visible_desktop_viewport(&stage, false).unwrap();
            let pointer = Pos2::new(
                cat_point[0] as f32 - viewport.cam_x,
                cat_point[1] as f32 + STAGE_Y_OFFSET - viewport.cam_y,
            );

            let mut render = |daily: &mut DailyState, cursor| {
                let input = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(
                        Pos2::ZERO,
                        Vec2::new(viewport.width, viewport.height),
                    )),
                    ..Default::default()
                };
                let mut rendered = None;
                let frame = ctx.run(input, |ctx| {
                    let output = renderer.render(
                        ctx, now, &stage, &settings, daily, Pomodoro::Idle, 0.0, &weather,
                        &clipboard, &mail, &[], None, &[], None, None, &mut None, &mut None, cursor,
                    );
                    rendered = Some(output.hit_snapshot);
                });
                (frame.shapes.iter().any(|cs| draws_text(&cs.shape, &label)), rendered.unwrap())
            };

            let mut daily = DailyState::default();
            let (caption_drawn, hover) = render(&mut daily, Some(pointer));
            assert!(caption_drawn, "普通悬停仍应绘制状态文字");
            let &(_, top, right, bottom) = hover.visual_extra_rects_px.first()
                .expect("状态文字和背景应完整纳入原生可视范围");
            assert!(!hover.contains_window_px(right - 2, (top + bottom) / 2));
            assert!(render(&mut daily, None).1.visual_extra_rects_px.is_empty());
            for (id, kind) in [
                ("sedentary-due", PersistedReminderKind::Sedentary),
                ("water-due", PersistedReminderKind::Water),
            ] {
                daily.reminders.push(PersistedReminder {
                    id: id.into(),
                    kind,
                    created_unix: now.timestamp(),
                    expires_unix: now.timestamp() + 600,
                    ..Default::default()
                });
                let _ = render(&mut daily, None);
                let (_, resting) = render(&mut daily, None);
                let (caption_drawn, _) = render(&mut daily, Some(pointer));
                assert!(
                    resting.ui_rects_px.is_empty(),
                    "桌宠头顶不应再常驻悬浮提醒图标条，scale={scale}"
                );
                assert!(caption_drawn, "移除头顶图标后悬停桌宠仍应正常显示状态文字，scale={scale}");
            }
            daily.reminders.clear();
            assert!(render(&mut daily, Some(pointer)).0, "提醒清除后应保持状态文字");
        }
    }
}
