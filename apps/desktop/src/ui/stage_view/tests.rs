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
            let mut settings = Settings {
                stage_scale: scale,
                ..Default::default()
            };
            settings.reminder_routing.health = Some(ReminderRoute::Pet);
            let mut renderer = StageRenderer {
                hide_beside_paw: true,
                pet_reminder_surfaces: Some((true, false)),
                viewport: Some(StageViewport::for_desktop(340.0, false, scale, false)),
                ..Default::default()
            };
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

    #[test]
    fn office_desk_supports_drag_right_click_zoom_and_aligned_hand_cursor() {
        use crate::assist::mail_otp::MailStatusSnapshot;
        use crate::assist::safe_clipboard::SafeClipboardService;
        use crate::care::{Pomodoro, WeatherPairSnapshot};
        use crate::config::{AssetPaths, DailyState, PawAnchorMode, PawVisibility, Settings};
        use crate::pet::behavior::{Behavior, StageEvaluator};
        use crate::pet::jb6_book::Jb6Atlas;
        use crate::pet::petpack::load_petpack_from_dir;
        use crate::shell::native_stage::{StageViewport, STAGE_Y_OFFSET};
        use crate::ui::office::desk as office_desk;
        use chrono::{Local, TimeZone};
        use eframe::egui::{self, Event, Modifiers, PointerButton, Pos2, Rect, Vec2};
        use std::path::Path;

        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .and_then(|p| p.parent())
            .expect("workspace root");
        let siamese = root.join("resources/petpacks/暹罗猫角色包/siamese-seal-point.petpack");
        let paths = if siamese.is_dir() {
            load_petpack_from_dir(&siamese).unwrap().1
        } else {
            AssetPaths::discover().unwrap()
        };
        let mut settings = Settings {
            office_mode: true,
            compact_mode: false,
            stage_scale: 0.6,
            paw_anchor_mode: PawAnchorMode::TopFixed,
            paw_visibility: PawVisibility::Hidden,
            paw_reduce_motion: true,
            ..Default::default()
        };
        if siamese.is_dir() {
            settings.active_petpack_dir = siamese.to_string_lossy().into_owned();
        }

        let atlas = Jb6Atlas::load(&paths).unwrap();
        let mut stage = StageEvaluator::new(atlas, Behavior::new(1, settings.profile.personality));
        stage.behavior.enter_office();
        stage.step_frame_without_cursor_gaze(0.016, None, false);

        let now = Local.with_ymd_and_hms(2026, 12, 4, 14, 0, 0).unwrap();
        let weather = WeatherPairSnapshot::default();
        let mail = MailStatusSnapshot::default();
        let clipboard = SafeClipboardService::start(false, || {});
        let mut daily = DailyState::default();
        let mut renderer = StageRenderer::default();
        let extra = office_desk::world_bounds(
            stage.behavior.x as f32,
            stage.atlas.office_scene_scale(),
        );
        let vp = StageViewport::for_desktop_with_extra(
            stage.behavior.x as f32,
            false,
            settings.stage_scale,
            false,
            Some(extra),
        );
        renderer.viewport = Some(vp);

        let ctx = egui::Context::default();
        crate::ui::theme::install_fonts_and_theme(&ctx);
        let stage_bounds = Rect::from_min_size(Pos2::ZERO, Vec2::new(vp.width, vp.height));
        let cat_win_x = stage.behavior.x as f32 - vp.cam_x;
        let ground_in_win = 286.0 + STAGE_Y_OFFSET - vp.cam_y;
        let desk = office_desk::visible_layout(
            &settings,
            &stage,
            stage_bounds,
            cat_win_x,
            ground_in_win,
            false,
        )
        .expect("office desk layout");
        let kb_center = desk.keyboard.center();
        let mouse_center = desk.mouse.center();

        let mut run_frame = |renderer: &mut StageRenderer,
                             stage: &StageEvaluator,
                             drawer: &mut Option<ActiveDrawer>,
                             cursor: Option<Pos2>,
                             events: Vec<Event>| {
            let mut input = egui::RawInput {
                screen_rect: Some(stage_bounds),
                events,
                ..Default::default()
            };
            input
                .viewports
                .get_mut(&egui::ViewportId::ROOT)
                .unwrap()
                .native_pixels_per_point = Some(1.0);
            let mut out = None;
            let _ = ctx.run(input, |ctx| {
                out = Some(renderer.render(
                    ctx,
                    now,
                    stage,
                    &settings,
                    &mut daily,
                    Pomodoro::Idle,
                    0.0,
                    &weather,
                    &clipboard,
                    &mail,
                    &[],
                    None,
                    &[],
                    None,
                    None,
                    drawer,
                    &mut None,
                    cursor,
                ));
            });
            out.unwrap()
        };

        let mut drawer = None;
        // 1. 键盘上按住并拖动超过 5.5pt -> 正常拖动整宠，松手不误开互动抽屉
        let _ = run_frame(&mut renderer, &stage, &mut drawer, Some(kb_center), vec![Event::PointerMoved(kb_center)]);
        let _ = run_frame(
            &mut renderer,
            &stage,
            &mut drawer,
            Some(kb_center),
            vec![
                Event::PointerMoved(kb_center),
                Event::PointerButton {
                    pos: kb_center,
                    button: PointerButton::Primary,
                    pressed: true,
                    modifiers: Modifiers::NONE,
                },
            ],
        );
        let dragged_to = kb_center + Vec2::new(14.0, 2.0);
        let drag_out = run_frame(
            &mut renderer,
            &stage,
            &mut drawer,
            Some(dragged_to),
            vec![Event::PointerMoved(dragged_to)],
        );
        assert!(drag_out.dragging_window, "按住办公键盘拖动应允许移动宠物");
        let release_out = run_frame(
            &mut renderer,
            &stage,
            &mut drawer,
            Some(kb_center),
            vec![
                Event::PointerMoved(kb_center),
                Event::PointerButton {
                    pos: kb_center,
                    button: PointerButton::Primary,
                    pressed: false,
                    modifiers: Modifiers::NONE,
                },
            ],
        );
        assert!(!release_out.dragging_window);
        assert_eq!(drawer, None, "拖动键盘结束松手不得误打开互动抽屉");

        // 2. 右键点击办公键盘 -> 打开桌宠互动抽屉
        let _ = run_frame(
            &mut renderer,
            &stage,
            &mut drawer,
            Some(kb_center),
            vec![
                Event::PointerMoved(kb_center),
                Event::PointerButton {
                    pos: kb_center,
                    button: PointerButton::Secondary,
                    pressed: true,
                    modifiers: Modifiers::NONE,
                },
            ],
        );
        let _ = run_frame(
            &mut renderer,
            &stage,
            &mut drawer,
            Some(kb_center),
            vec![
                Event::PointerMoved(kb_center),
                Event::PointerButton {
                    pos: kb_center,
                    button: PointerButton::Secondary,
                    pressed: false,
                    modifiers: Modifiers::NONE,
                },
            ],
        );
        assert_eq!(drawer, Some(ActiveDrawer::Bed), "右键点击办公键盘应打开互动抽屉");
        drawer = None;

        // 3. 在办公键盘与鼠标上滚动滚轮 -> 触发桌宠缩放
        for pt in [kb_center, mouse_center] {
            let zoom_out = run_frame(
                &mut renderer,
                &stage,
                &mut drawer,
                Some(pt),
                vec![
                    Event::PointerMoved(pt),
                    Event::MouseWheel {
                        unit: egui::MouseWheelUnit::Line,
                        delta: Vec2::new(0.0, 1.0),
                        modifiers: Modifiers::NONE,
                    },
                ],
            );
            assert!(
                zoom_out
                    .commands
                    .iter()
                    .any(|c| matches!(c, StageCommand::ZoomPetAtPointer { .. })),
                "在办公键鼠 {pt:?} 上滚轮缩放应生效"
            );
        }

        // 4. 办公模式下触发顺毛掌心光标时，其 visual_extra_rects_px 必须落在 head.rect 内而非漂移到头顶空域
        renderer.zoom_hover_until = 0.0;
        let head = renderer.office_head(desk, &stage, &settings);
        let head_center_u = 0.5_f32;
        let head_center_v = 0.50_f32;
        stage.hand_visible = true;
        stage.hand_point = [
            stage.behavior.x - 160.0 + f64::from(head_center_u) * 320.0,
            stage.behavior.y - 300.0 + f64::from(head_center_v) * 320.0,
        ];
        let hand_out = run_frame(&mut renderer, &stage, &mut drawer, None, vec![]);
        let &(hl, ht, hr, hb) = hand_out
            .hit_snapshot
            .visual_extra_rects_px
            .first()
            .expect("hand_visible 应登记顺毛光标可视矩形");
        let hand_center = Pos2::new((hl + hr) as f32 * 0.5, (ht + hb) as f32 * 0.5);
        let expected = Pos2::new(
            head.rect.min.x + head_center_u * head.rect.width(),
            head.rect.min.y + head_center_v * head.rect.height(),
        );
        assert!(
            hand_center.distance(expected) <= 1.5,
            "办公模式顺毛光标必须锚定在 head.rect 上，而非漂移到猫头上方空域: got={hand_center:?}, expected={expected:?}"
        );
    }
}
