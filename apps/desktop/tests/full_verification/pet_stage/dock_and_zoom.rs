//! 贴边探头停靠、边缘拖出完整身形、65% 缩放字号对比度、滚轮缩放锚点与停靠模式保持测试。

#[allow(unused_imports)]
use crate::common::*;

#[test]
fn edge_peek_dock_modes_transform_petting_and_non_occluding_bubbles() {
    use pawkit::config::EdgeDock;
    use pawkit::shell::native_stage::{PeekTransform, COMPACT_STAGE_H, COMPACT_STAGE_W};

    // 1. 验证左 / 右 / 底三边 PeekTransform 正逆变换数学精确性与探头可见范围
    for dock in EdgeDock::ALL {
        let along = Some(match dock {
            EdgeDock::Bottom => 180.0,
            _ => 296.0,
        });
        for lean in [-0.55f32, 0.0, 0.5, 1.0] {
            let tf = PeekTransform::new(dock, COMPACT_STAGE_W, COMPACT_STAGE_H, along, lean, 1.25);
            for u in [0.28f32, 0.504, 0.72] {
                for v in [0.35f32, 0.455, 0.58] {
                    let p_win = tf.uv_to_window(u, v);
                    let (u2, v2) = tf.window_to_uv(p_win.x, p_win.y);
                    assert!(
                        (u - u2).abs() < 1e-4 && (v - v2).abs() < 1e-4,
                        "PeekTransform uv 正逆变换误差过大: dock={dock:?}, lean={lean}, ({u},{v}) -> ({u2},{v2})"
                    );
                }
            }
            let spt = [302.0f64, 152.0f64];
            let wpt = tf.stage_to_window(spt[0], spt[1], 300.0, 294.0);
            let spt2 = tf.window_to_stage(wpt.x, wpt.y, 300.0, 294.0);
            assert!(
                (spt[0] - spt2[0]).abs() < 1e-3 && (spt[1] - spt2[1]).abs() < 1e-3,
                "PeekTransform stage 正逆变换误差过大: dock={dock:?}, {spt:?} vs {spt2:?}"
            );
        }
    }

    // 2. 验证三边贴边探头渲染、轮廓穿透命中、消息气泡零遮挡、以及旋转逆变换摸头闭环
    let _data_dir_guard = PEEKO_DATA_DIR_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let temp_dir = std::env::temp_dir().join(format!("peeko-peek-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&temp_dir);
    std::fs::create_dir_all(&temp_dir).unwrap();
    std::env::set_var("PEEKO_DATA_DIR", &temp_dir);

    let ctx = egui::Context::default();
    pawkit::ui::theme::install_fonts_and_theme(&ctx);

    let paths = AssetPaths::discover().unwrap();
    let atlas = Jb6Atlas::load(&paths).unwrap();
    let mut b = Behavior::new(2027, Personality::Gentle);
    b.automatic = false;
    b.set_edge_peek(true);
    let mut stage = StageEvaluator::new(atlas, b);
    for _ in 0..8 {
        stage.step_frame(1.0 / 60.0, None, false);
    }

    let (u0, v0, u1, v1) = stage.current_mask.opaque_bounds_uv().unwrap();
    let tight = pawkit::shell::native_stage::StageViewport::for_peek(false);
    for dock in EdgeDock::ALL {
        for lean in [0.0, 1.0] {
            for along in [None, Some(0.0), Some(1000.0)] {
                let tf = PeekTransform::new(dock, tight.width, tight.height, along, lean, 1.25);
                for (u, v) in [(u0, v0), (u1, v0), (u0, v1), (u1, v1)] {
                    let p = tf.uv_to_window(u, v);
                    assert!(
                        p.x >= 2.0 && p.x <= tight.width - 2.0
                            && p.y >= 2.0 && p.y <= tight.height - 2.0,
                        "Miniature must fit on screen, dock={dock:?}, lean={lean}, corner={p:?}"
                    );
                }
            }
        }
    }

    let mut settings = Settings {
        office_mode: false,
        stage_scale: 1.0,
        paw_anchor_mode: pawkit::config::PawAnchorMode::BesideCat,
        ..Settings::default()
    };
    let mut daily = DailyState::load("2026-11-13");
    let weather = WeatherPairSnapshot::default();
    let clip_svc = SafeClipboardService::start(false, || {});
    let mail_snap = MailStatusSnapshot::default();
    let mut renderer = StageRenderer::default();
    let now = Local.with_ymd_and_hms(2026, 11, 13, 16, 30, 0).unwrap();

    for dock in EdgeDock::ALL {
        settings.edge_dock = Some(dock);
        renderer.peek_along_pt = Some(match dock {
            EdgeDock::Bottom => 180.0,
            _ => 296.0,
        });

        let mut active_drawer = None;
        let mut bubble = Some(SpeechBubble {
            title: "微信收到消息".into(),
            body: String::new(),
            action_label: Some("查看".into()),
            action: Some(BubbleAction::OpenMessenger(Some(UnreadItem {
                client: MessengerClient::WeChat,
                pid: 4321,
                window: 98765,
            }))),
            remaining_secs: 8.0,
            is_messenger_alert: true,
        });

        // 连续推进 24 帧使 peek_lean 收敛到 1.0 且 egui Area pivot 收敛
        let mut last_snap = None;
        for _ in 0..24 {
            stage.step_frame(1.0 / 60.0, None, false);
            let _ = ctx.run(egui::RawInput::default(), |ctx| {
                let out = renderer.render(
                    ctx,
                    now,
                    &stage,
                    &settings,
                    &mut daily,
                    Pomodoro::Idle,
                    0.0,
                    &weather,
                    &clip_svc,
                    &mail_snap,
                    &[],
                    None,
                    &[],
                    None,
                    None,
                    &mut active_drawer,
                    &mut bubble,
                    None,
                );
                last_snap = Some(out.hit_snapshot);
            });
        }

        let snap = last_snap.unwrap();
        let tf = PeekTransform::new(
            dock,
            COMPACT_STAGE_W,
            COMPACT_STAGE_H,
            renderer.peek_along_pt,
            renderer.peek_lean,
            stage.life_time as f32,
        );
        let eye_px = tf.uv_to_window(0.504, 0.455);
        assert!(
            snap.contains_window_px(eye_px.x.round() as i32, eye_px.y.round() as i32),
            "贴边探头时小脑袋双眼位置必须命中交互区: dock={dock:?}, eye_px={eye_px:?}"
        );
        // 窗口内侧桌面空白区必须 100% 鼠标穿透，绝不拦截底层办公窗口
        assert!(
            !snap.contains_window_px(180, 48),
            "贴边探头窗口内侧空白区域必须保持 100% 穿透: dock={dock:?}"
        );

        let (u0, v0, u1, v1) = snap
            .cat_mask
            .opaque_bounds_uv()
            .expect("贴边探头变形遮罩应包含可见猫头轮廓");
        let (cl, ct, cr, cb) = snap.cat_rect_px;
        if stage.atlas.edge_peek_sprite(dock).is_some() {
            match dock {
                EdgeDock::Left => assert_eq!(cl, 0, "扶边素材应紧贴左边界"),
                EdgeDock::Right => assert_eq!(cr, COMPACT_STAGE_W as i32, "扶边素材应紧贴右边界"),
                EdgeDock::Bottom => assert_eq!(cb, COMPACT_STAGE_H as i32, "搭爪素材应紧贴底边界"),
            }
        }
        let vis_l = cl + ((cr - cl) as f32 * u0).round() as i32;
        let vis_t = ct + ((cb - ct) as f32 * v0).round() as i32;
        let vis_r = cl + ((cr - cl) as f32 * u1).round() as i32;
        let vis_b = ct + ((cb - ct) as f32 * v1).round() as i32;

        let bubble_rect = *snap.ui_rects_px.last().expect("贴边模式应生成内侧消息胶囊");
        println!(
            "[EdgePeek Geometry] dock={dock:?}, lean={:.2}, vis_cat=({vis_l},{vis_t},{vis_r},{vis_b}), bubble={bubble_rect:?}",
            renderer.peek_lean
        );

        assert!(
            bubble_rect.0 >= 0
                && bubble_rect.1 >= 0
                && bubble_rect.2 <= COMPACT_STAGE_W as i32
                && bubble_rect.3 <= COMPACT_STAGE_H as i32,
            "贴边消息气泡越出窗口边界: dock={dock:?}, bubble={bubble_rect:?}"
        );
        match dock {
            EdgeDock::Right => assert!(
                bubble_rect.2 < vis_l,
                "右贴边消息气泡遮挡了探出的小脑袋: bubble_right={} >= vis_cat_left={vis_l}",
                bubble_rect.2
            ),
            EdgeDock::Left => assert!(
                bubble_rect.0 > vis_r,
                "左贴边消息气泡遮挡了探出的小脑袋: bubble_left={} <= vis_cat_right={vis_r}",
                bubble_rect.0
            ),
            EdgeDock::Bottom => assert!(
                bubble_rect.3 < vis_t,
                "底贴边消息气泡遮挡了探出的小脑袋: bubble_bottom={} >= vis_cat_top={vis_t}",
                bubble_rect.3
            ),
        }
    }

    // 3. 验证贴边状态下无点击顺毛：光标沿旋转后的小脑袋轻抚，触发 pet-head 眯眼享受且绝不跳回横躺 Play
    let dock = EdgeDock::Right;
    let tf = PeekTransform::new(dock, COMPACT_STAGE_W, COMPACT_STAGE_H, Some(296.0), 1.0, 2.0);
    let mut engaged_head = false;
    for i in 0..90 {
        let phase = (i as f32 * 0.16).sin();
        let u = 0.504 + phase * 0.09;
        let v = 0.43;
        let win_pt = tf.uv_to_window(u, v);
        let stage_pt = tf.window_to_stage(
            win_pt.x,
            win_pt.y,
            stage.behavior.x,
            stage.behavior.y,
        );
        stage.step_frame(1.0 / 60.0, Some(stage_pt), false);
        if stage.petting.engaged {
            assert!(
                stage.petting.head,
                "贴边探头抚摸必须锁定为摸头(pet-head)，不能误入摸背横躺姿态"
            );
            engaged_head = true;
        }
        assert_eq!(stage.behavior.current, Activity::FrontSit);
    }
    assert!(engaged_head, "在旋转贴边探头的小脑袋上移动鼠标应顺畅触发无点击摸头享受");

    // 唤回桌面后应恢复原位与正常活动
    stage.behavior.set_edge_peek(false);
    assert!(!stage.behavior.edge_peek);

    let _ = std::fs::remove_dir_all(&temp_dir);
}

#[test]
fn edge_drag_lifts_full_pet_before_release() {
    use pawkit::config::EdgeDock;
    use pawkit::shell::native_stage::{rect_to_px, reanchor_after_desktop_drag, StageViewport,
        WORLD_GROUND_Y};

    let atlas = Jb6Atlas::load(&AssetPaths::discover().unwrap()).unwrap();
    let mut behavior = Behavior::new(2027, Personality::Gentle);
    behavior.automatic = false;
    behavior.set_edge_peek(true);
    let mut stage = StageEvaluator::new(atlas, behavior);
    stage.step_frame(1.0 / 60.0, None, false);

    let weather = WeatherPairSnapshot::default();
    let clip_svc = SafeClipboardService::start(false, || {});
    let mail = MailStatusSnapshot::default();
    let mut daily = DailyState::default();
    let now = Local::now();
    let vp = StageViewport::for_peek(false);
    let canvas = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(vp.width, vp.height));

    for dock in EdgeDock::ALL {
        let ctx = egui::Context::default();
        pawkit::ui::theme::install_fonts_and_theme(&ctx);
        let settings = Settings {
            edge_dock: Some(dock),
            paw_visibility: pawkit::config::PawVisibility::Hidden,
            ..Settings::default()
        };
        let mut renderer = StageRenderer::default();
        renderer.viewport = Some(vp);
        let mut drawer = None;
        let mut bubble = None;
        let mut run = |events, cursor, native_down| {
            renderer.native_drag_button_down = native_down;
            let mut result = None;
            let _ = ctx.run(egui::RawInput {
                screen_rect: Some(canvas),
                events,
                ..Default::default()
            }, |ctx| {
                result = Some(renderer.render(
                    ctx, now, &stage, &settings, &mut daily, Pomodoro::Idle, 0.0, &weather,
                    &clip_svc, &mail, &[], None, &[], None, None, &mut drawer, &mut bubble, cursor,
                ));
            });
            result.unwrap()
        };

        let peek = run(vec![], None, None);
        assert!(peek.edge_carry.is_none());
        let (l, t, r, b) = peek.hit_snapshot.cat_rect_px;
        let grab = (l..r).flat_map(|x| (t..b).map(move |y| (x, y)))
            .find(|&(x, y)| peek.hit_snapshot.contains_window_px(x, y)).unwrap();
        let grab = egui::pos2(grab.0 as f32, grab.1 as f32);
        let button = |pos, pressed| egui::Event::PointerButton {
            pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE,
        };
        let hover = run(vec![egui::Event::PointerMoved(grab)], Some(grab), None);
        assert!(hover.hit_snapshot.ui_rects_px.is_empty(), "{dock:?}: 悬停不应生成快捷栏");
        run(vec![button(grab, true)], Some(grab), None);
        run(vec![button(grab, false)], Some(grab), None);
        let after_tap = run(vec![], Some(grab), None);
        assert!(after_tap.hit_snapshot.ui_rects_px.is_empty(), "{dock:?}: 单击不应弹出唤回气泡");
        let press = run(vec![egui::Event::PointerMoved(grab), button(grab, true)], Some(grab), None);
        assert!(press.edge_carry.is_none(), "{dock:?}: press alone keeps the peek");
        let pulled = grab + egui::vec2(8.0, 0.0);
        let lift = run(vec![egui::Event::PointerMoved(pulled)], Some(pulled), None);
        assert!(lift.drag_started_this_frame, "{dock:?}");
        let carry = lift.edge_carry.expect("the first drag frame uses the full pet");
        assert_eq!(carry.sprite.width(), 320.0);
        assert!(canvas.contains_rect(carry.visible), "{dock:?}: {carry:?}");
        assert_eq!(lift.hit_snapshot.cat_rect_px, rect_to_px(carry.sprite, 1.0));
        assert_eq!(lift.hit_snapshot.cat_mask.bits, stage.current_mask.bits);
        assert_eq!(settings.edge_dock, Some(dock));

        let held = run(vec![egui::Event::PointerMoved(pulled)], Some(pulled), Some(true));
        assert!(held.dragging_window);
        assert_eq!(held.edge_carry.unwrap().sprite, carry.sprite);
        let release = run(vec![], Some(pulled), Some(false));
        assert!(release.drag_ended_this_frame && !release.dragging_window);
        assert_eq!(release.edge_carry.unwrap().sprite, carry.sprite);
        let no_restart = run(vec![egui::Event::PointerMoved(pulled)], Some(pulled), None);
        assert!(!no_restart.dragging_window, "丢失鼠标松开事件后不应重新开始拖拽");
        let restored_peek = run(vec![button(pulled, false)], None, None);
        assert_eq!(restored_peek.hit_snapshot.cat_rect_px, peek.hit_snapshot.cat_rect_px);

        let work = (-1680, -140, 0, 890);
        for ppp in [0.65, 1.0, 1.5] {
            let from = carry.window_origin((-880, 300), ppp);
            for (cx, cy) in [(-1679, 200), (-1, 200), (-850, 889), (15, 200)] {
                let to = carry.window_origin((cx, cy), ppp);
                assert_eq!((to.0 - from.0, to.1 - from.1), (cx + 880, cy - 300),
                    "{dock:?}: 靠边或跨屏时，拖住的进宝应完整跟随鼠标位移");
            }
            let cat_x = stage.behavior.x as f32;
            let origin = carry.window_origin((-880, 300), ppp);
            let drop_vp = carry.drop_viewport(cat_x, false, vp.width, vp.height);
            let (desktop, _) = reanchor_after_desktop_drag(
                origin, drop_vp, cat_x, false, false, ppp, work,
            );
            let held_x = origin.0 as f32 + carry.sprite.center().x * ppp;
            let held_y = origin.1 as f32 + (carry.sprite.top() + 300.0) * ppp;
            assert!((desktop[0] + cat_x * ppp - held_x).abs() <= 1.0);
            assert!((desktop[1] + WORLD_GROUND_Y * ppp - held_y).abs() <= 1.0);
        }
    }
}

#[test]
fn stage_typography_clarity_contrast_and_65pct_scale_non_clipping() {
    use pawkit::config::EdgeDock;
    use pawkit::shell::native_stage::{COMPACT_STAGE_H, COMPACT_STAGE_W, FULL_STAGE_W};
    use pawkit::ui::theme::{
        SettingsPalette, Weight, stage_font, stage_ui_scale, COCOA_TEXT, CREAM_CARD, MUTED_TEXT,
        OATMEAL_BG,
    };

    fn wcag_luminance(c: egui::Color32) -> f64 {
        let lin = |u: u8| {
            let s = u as f64 / 255.0;
            if s <= 0.03928 {
                s / 12.92
            } else {
                ((s + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * lin(c.r()) + 0.7152 * lin(c.g()) + 0.0722 * lin(c.b())
    }
    fn contrast_ratio(a: egui::Color32, b: egui::Color32) -> f64 {
        let (l1, l2) = (wcag_luminance(a), wcag_luminance(b));
        (l1.max(l2) + 0.05) / (l1.min(l2) + 0.05)
    }

    // 1. 验证舞台与双色设置面板文字对比度全面达到 WCAG AA+/AAA 级
    let cr_stage_main = contrast_ratio(COCOA_TEXT, CREAM_CARD);
    let cr_stage_muted = contrast_ratio(MUTED_TEXT, OATMEAL_BG);
    let light_pal = SettingsPalette::cream_light();
    let dark_pal = SettingsPalette::mocha_dark();
    let cr_light_muted = contrast_ratio(light_pal.muted, light_pal.card_bg);
    let cr_dark_muted = contrast_ratio(dark_pal.muted, dark_pal.card_bg);
    assert!(
        cr_stage_main >= 12.0,
        "舞台主文字对比度必须达到 AAA 级 (>=12.0): 实际 {cr_stage_main:.2}"
    );
    assert!(
        cr_stage_muted >= 4.8 && cr_light_muted >= 5.0 && cr_dark_muted >= 5.5,
        "舞台与深浅设置本的次要说明字对比度均须 >=4.8: stage={cr_stage_muted:.2}, light={cr_light_muted:.2}, dark={cr_dark_muted:.2}"
    );

    // 2. 验证在任意舞台缩放（尤其 65% 小猫模式）下，桌面状态条与底部胶囊文字始终保持 >=13.0 原生 pt 清晰大字
    for &scale in &[0.65f32, 0.75, 0.85, 1.0, 1.15, 1.25] {
        let ui_s = stage_ui_scale(scale);
        let pill_fid = stage_font(12.2, Weight::Semibold, ui_s);
        let cap_fid = stage_font(12.6, Weight::Semibold, ui_s);
        let eff_pill_pt = pill_fid.size * scale;
        let eff_cap_pt = cap_fid.size * scale;
        assert!(
            eff_pill_pt >= 13.0 && eff_cap_pt >= 13.3,
            "scale={scale} 下底部胶囊与状态条真实字号过小: pill={eff_pill_pt:.2}pt, cap={eff_cap_pt:.2}pt"
        );
    }

    // 3. 在 65% 小猫缩放 × 100% / 150% 系统 DPI 下全量运行无头舞台，验证零越界裁切与零猫头遮挡
    let _data_dir_guard = PEEKO_DATA_DIR_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let temp_dir = std::env::temp_dir().join(format!("peeko-typo-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&temp_dir);
    std::fs::create_dir_all(&temp_dir).unwrap();
    std::env::set_var("PEEKO_DATA_DIR", &temp_dir);

    let ctx = egui::Context::default();
    pawkit::ui::theme::install_fonts_and_theme(&ctx);

    let paths = AssetPaths::discover().unwrap();
    let atlas = Jb6Atlas::load(&paths).unwrap();
    let mut b = Behavior::new(2028, Personality::Gentle);
    b.automatic = false;
    let mut stage = StageEvaluator::new(atlas, b);
    for _ in 0..8 {
        stage.step_frame(1.0 / 60.0, None, false);
    }

    let mut settings = Settings {
        stage_scale: 0.65,
        office_mode: false,
        paw_anchor_mode: pawkit::config::PawAnchorMode::BesideCat,
        ..Settings::default()
    };
    let mut daily = DailyState::load("2026-11-14");
    daily.todos.push(TodoItem::new("给进宝添纯净水".into(), 0));
    let weather = WeatherPairSnapshot::default();
    let clip_svc = SafeClipboardService::start(false, || {});
    let mail_snap = MailStatusSnapshot::default();
    let mut renderer = StageRenderer::default();
    let now = Local.with_ymd_and_hms(2026, 11, 14, 15, 20, 0).unwrap();

    for &os_dpi in &[1.0f32, 1.5] {
        let ppp = settings.stage_scale * os_dpi;
        for &compact in &[false, true] {
            settings.compact_mode = compact;
            settings.edge_dock = None;
            stage.behavior.set_compact_mode(compact);
            stage.step_frame(1.0 / 60.0, Some([stage.behavior.x, stage.behavior.y - 80.0]), false);

            let sw_pt = if compact { COMPACT_STAGE_W } else { FULL_STAGE_W };
            let sh_pt = COMPACT_STAGE_H;
            let sw_px = (sw_pt * ppp).round() as i32;
            let sh_px = (sh_pt * ppp).round() as i32;
            let ox = if compact {
                pawkit::shell::native_stage::COMPACT_X_OFFSET
            } else {
                0.0
            };
            let hover_cursor = Some(egui::pos2(
                stage.behavior.x as f32 + ox,
                stage.behavior.y as f32 + 140.0 - 80.0,
            ));

            // (a) 悬停耳边状态胶囊 + 专注徽章 + 猫爪软垫（无底部 5 胶囊栏）
            let mut active_drawer = None;
            let mut bubble = None;
            let mut snap_hover = None;
            let mut raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(sw_pt, sh_pt),
                )),
                ..Default::default()
            };
            raw.viewports
                .entry(egui::ViewportId::ROOT)
                .or_default()
                .native_pixels_per_point = Some(ppp);
            let hover_full = ctx.run(raw.clone(), |ctx| {
                let out = renderer.render(
                    ctx,
                    now,
                    &stage,
                    &settings,
                    &mut daily,
                    Pomodoro::Focusing {
                        total_secs: 1500,
                        remaining: 1234.0,
                    },
                    1800.0,
                    &weather,
                    &clip_svc,
                    &mail_snap,
                    &[],
                    None,
                    &[],
                    None,
                    None,
                    &mut active_drawer,
                    &mut bubble,
                    hover_cursor,
                );
                snap_hover = Some(out.hit_snapshot);
            });
            fn collect_hover_texts(shape: &egui::epaint::Shape, out: &mut Vec<String>) {
                match shape {
                    egui::epaint::Shape::Text(ts) => out.push(ts.galley.text().to_string()),
                    egui::epaint::Shape::Vec(v) => {
                        for s in v {
                            collect_hover_texts(s, out);
                        }
                    }
                    _ => {}
                }
            }
            let mut hover_texts = Vec::new();
            for cs in &hover_full.shapes {
                collect_hover_texts(&cs.shape, &mut hover_texts);
            }
            for forbidden in ["动作", "饮水", "收纳", "贴边", "设置"] {
                assert!(
                    !hover_texts.iter().any(|t| t == forbidden),
                    "桌面悬停不得再出现旧底部胶囊按钮 {forbidden:?}: {hover_texts:?}"
                );
            }
            let snap_hover = snap_hover.unwrap();
            assert!(
                snap_hover.ui_rects_px.len() >= 2,
                "65% 缩放悬停时应生成猫爪软垫与专注徽章交互区"
            );
            for &(l, t, r, b_px) in &snap_hover.ui_rects_px {
                assert!(
                    l >= -2 && t >= -2 && r <= sw_px + 2 && b_px <= sh_px + 2,
                    "65% 缩放下猫爪/徽章越出窗口: compact={compact}, ppp={ppp}, rect=({l},{t},{r},{b_px}) vs {sw_px}x{sh_px}"
                );
            }

            // (b) 65% 缩放下的大字号头顶消息气泡（含主标题 + 副标题 + 按钮）零遮挡猫耳、零越顶边界
            let mut b_test = Some(SpeechBubble {
                title: "该喝口温水啦~".into(),
                body: "进宝陪你小小抿一口补充水分".into(),
                action_label: Some("+ 喝一杯".into()),
                action: Some(BubbleAction::DrinkWater),
                remaining_secs: 8.0,
                is_messenger_alert: false,
            });
            let mut snap_b = None;
            for _ in 0..2 {
                let _ = ctx.run(raw.clone(), |ctx| {
                    let out = renderer.render(
                        ctx,
                        now,
                        &stage,
                        &settings,
                        &mut daily,
                        Pomodoro::Idle,
                        0.0,
                        &weather,
                        &clip_svc,
                        &mail_snap,
                        &[],
                        None,
                        &[],
                        None,
                        None,
                        &mut active_drawer,
                        &mut b_test,
                        None,
                    );
                    snap_b = Some(out.hit_snapshot);
                });
            }
            let snap_b = snap_b.unwrap();
            let b_rect = *snap_b.ui_rects_px.last().unwrap();
            let (_, cat_t, _, cat_b) = snap_b.cat_rect_px;
            let ear_top_px = cat_t
                + ((cat_b - cat_t) as f32 * stage.current_mask.top_opaque_v().unwrap()).round()
                    as i32;
            assert!(
                b_rect.0 >= 0 && b_rect.1 >= 0 && b_rect.2 <= sw_px,
                "65% 缩放下大字气泡越出窗口边界: compact={compact}, rect={b_rect:?}, sw_px={sw_px}"
            );
            assert!(
                b_rect.3 < ear_top_px,
                "65% 缩放下大字气泡遮挡了猫耳: compact={compact}, bubble_bot={} >= ear_top={ear_top_px}",
                b_rect.3
            );

            // (c) 65% 缩放下三大弹出抽屉均完整落于舞台窗口内，绝不纵向或横向溢出
            for d_kind in [ActiveDrawer::Bed, ActiveDrawer::Bowl, ActiveDrawer::Yarn] {
                let mut open_d = Some(d_kind);
                let mut no_b = None;
                let mut snap_d = None;
                for _ in 0..2 {
                    let _ = ctx.run(raw.clone(), |ctx| {
                        let out = renderer.render(
                            ctx,
                            now,
                            &stage,
                            &settings,
                            &mut daily,
                            Pomodoro::Idle,
                            2400.0,
                            &weather,
                            &clip_svc,
                            &mail_snap,
                            &[UnreadItem {
                                client: MessengerClient::WeChat,
                                pid: 100,
                                window: 200,
                            }],
                            Some(&MediaSnapshot {
                                playing: true,
                                title: "Sunny Afternoon Jazz".into(),
                                artist: "Jinbao Trio".into(),
                                source: "Spotify.exe".into(),
                                ..Default::default()
                            }),
                            &[BtDevice {
                                id: "AA11BB22CC33".into(),
                                name: "AirPods Pro".into(),
                                kind: BtDeviceKind::Earbuds,
                                battery: Some(85),
                                connected: true,
                                ..Default::default()
                            }],
                            None,
                            None,
                            &mut open_d,
                            &mut no_b,
                            None,
                        );
                        snap_d = Some(out.hit_snapshot);
                    });
                }
                let d_rect = *snap_d.unwrap().ui_rects_px.last().unwrap();
                assert!(
                    d_rect.0 >= 0 && d_rect.1 >= 0 && d_rect.2 <= sw_px + 2 && d_rect.3 <= sh_px + 2,
                    "65% 缩放下抽屉 {d_kind:?} 越出窗口: compact={compact}, ppp={ppp}, d_rect={d_rect:?} vs {sw_px}x{sh_px}"
                );
            }
        }

        // (d) 65% 缩放下三边贴边探头微胶囊栏全部严格落在 360x470 逻辑视口内
        settings.compact_mode = false;
        stage.behavior.set_compact_mode(false);
        stage.behavior.set_edge_peek(true);
        for dock in EdgeDock::ALL {
            settings.edge_dock = Some(dock);
            renderer.peek_along_pt = Some(match dock {
                EdgeDock::Bottom => 180.0,
                _ => 296.0,
            });
            let sw_px = (COMPACT_STAGE_W * ppp).round() as i32;
            let sh_px = (COMPACT_STAGE_H * ppp).round() as i32;
            let mut raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(COMPACT_STAGE_W, COMPACT_STAGE_H),
                )),
                ..Default::default()
            };
            raw.viewports
                .entry(egui::ViewportId::ROOT)
                .or_default()
                .native_pixels_per_point = Some(ppp);
            let mut active_drawer = None;
            let mut no_b = None;
            let mut snap_p = None;
            for _ in 0..16 {
                stage.step_frame(1.0 / 60.0, None, false);
                let tf = pawkit::shell::native_stage::PeekTransform::new(
                    dock,
                    COMPACT_STAGE_W,
                    COMPACT_STAGE_H,
                    renderer.peek_along_pt,
                    renderer.peek_lean,
                    stage.life_time as f32,
                );
                let hover_eye = Some(tf.uv_to_window(0.504, 0.455));
                let _ = ctx.run(raw.clone(), |ctx| {
                    let out = renderer.render(
                        ctx,
                        now,
                        &stage,
                        &settings,
                        &mut daily,
                        Pomodoro::Idle,
                        0.0,
                        &weather,
                        &clip_svc,
                        &mail_snap,
                        &[],
                        None,
                        &[],
                        None,
                        None,
                        &mut active_drawer,
                        &mut no_b,
                        hover_eye,
                    );
                    snap_p = Some(out.hit_snapshot);
                });
            }
            let snap_p = snap_p.unwrap();
            let bar_r = *snap_p.ui_rects_px.last().expect("贴边悬停应生成微胶囊栏");
            assert!(
                bar_r.0 >= 0 && bar_r.1 >= 0 && bar_r.2 <= sw_px + 4 && bar_r.3 <= sh_px + 4,
                "65% 缩放贴边微胶囊越界: dock={dock:?}, ppp={ppp}, bar={bar_r:?} vs {sw_px}x{sh_px}"
            );
        }
        stage.behavior.set_edge_peek(false);
    }

    let _ = std::fs::remove_dir_all(&temp_dir);
    println!(
        "[TypographyClarity] Contrast AAA={cr_stage_main:.2}:1, 65% scale effective pill >=13.2pt, zero clipping across Full/Compact/Peek/Drawers verified!"
    );
}

#[cfg(windows)]
#[test]
fn nest_keeps_its_size_and_wheel_zooms_only_on_the_pet() {
    use pawkit::config::{DesktopSkinPreset, PawAnchorMode, PawVisibility, PetDisplayMode};
    use pawkit::shell::native_stage::StageViewport;
    use pawkit::ui::stage_view::StageCommand;

    let paths = AssetPaths::discover().unwrap();
    let mut behavior = Behavior::new(77, Personality::Gentle);
    behavior.automatic = false;
    behavior.current = Activity::FrontSit;
    behavior.phase = Phase::Rest;
    behavior.set_compact_mode(true);
    behavior.x = 180.0;
    behavior.y = 286.0;
    let stage = StageEvaluator::new(Jb6Atlas::load(&paths).unwrap(), behavior);

    let ctx = egui::Context::default();
    pawkit::ui::theme::install_fonts_and_theme(&ctx);
    let now = Local.with_ymd_and_hms(2026, 11, 15, 14, 0, 0).unwrap();
    let weather = WeatherPairSnapshot::default();
    let mail = MailStatusSnapshot::default();
    let clipboard = SafeClipboardService::start(false, || {});
    let mut daily = DailyState::default();
    let mut renderer = StageRenderer::default();
    let mut settings = Settings {
        compact_mode: true,
        office_mode: false,
        paw_anchor_mode: PawAnchorMode::TopFixed,
        paw_visibility: PawVisibility::Hidden,
        paw_reduce_motion: true,
        ..Settings::default()
    };

    fn visible_rect(
        shape: &egui::epaint::Shape,
        clip: egui::Rect,
        label: &str,
    ) -> Option<egui::Rect> {
        match shape {
            egui::epaint::Shape::Text(text) if text.galley.text() == label => {
                let rect = text.visual_bounding_rect();
                clip.expand(0.5).contains_rect(rect).then_some(rect)
            }
            egui::epaint::Shape::Vec(shapes) => shapes.iter()
                .find_map(|shape| visible_rect(shape, clip, label)),
            _ => None,
        }
    }

    let action_rects = |frame: &egui::FullOutput| {
        Activity::ALL.into_iter().map(Activity::short_label)
            .chain(SittingAction::INTERACTIVE_MENU.into_iter().map(SittingAction::short_label))
            .chain(PetDisplayMode::ALL.into_iter().map(PetDisplayMode::label))
            .chain(["互动动作", "端坐小动作", "舔爪洗脸", "伸个懒腰", "睡醒散步"])
            .map(|label| frame.shapes.iter()
                .find_map(|shape| visible_rect(&shape.shape, shape.clip_rect, label))
                .unwrap_or_else(|| panic!("小窝中「{label}」没有完整绘制")))
            .collect::<Vec<_>>()
    };

    let mut previous_scale = None;
    let mut render = |settings: &Settings, drawer: &mut Option<ActiveDrawer>, dpi, wheel| {
        let viewport = StageViewport::for_desktop(
            stage.behavior.x as f32, true, settings.stage_scale, drawer.is_some(),
        );
        renderer.viewport = Some(viewport);
        let old_scale = previous_scale.replace(settings.stage_scale).unwrap_or(settings.stage_scale);
        let raw_size = egui::vec2(viewport.width, viewport.height)
            * (old_scale / settings.stage_scale).min(1.0);
        let mut input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO, raw_size,
            )),
            ..Default::default()
        };
        input.viewports.get_mut(&egui::ViewportId::ROOT).unwrap().native_pixels_per_point =
            Some(dpi * settings.stage_scale);
        let mut cursor = None;
        if let Some((position, delta)) = wheel {
            cursor = Some(position);
            input.events.push(egui::Event::PointerMoved(position));
            input.events.push(egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Line,
                delta: egui::vec2(0.0, delta),
                modifiers: egui::Modifiers::NONE,
            });
        }
        let mut output = None;
        let frame = ctx.run(input, |ctx| {
            output = Some(renderer.render(
                ctx, now, &stage, settings, &mut daily, Pomodoro::Idle, 0.0, &weather,
                &clipboard, &mail, &[], None, &[], None, None, drawer, &mut None, cursor,
            ));
        });
        (output.unwrap(), frame)
    };

    let mut drawer = Some(ActiveDrawer::Bed);
    for theme in [DesktopSkinPreset::WarmPorcelain, DesktopSkinPreset::MochaNight] {
        settings.desktop_skin = theme;
        for dpi in [1.0, 1.5] {
            let (expected_width, expected_height) = (226.0 * dpi, 180.0 * dpi);
            for scale in [0.4, 0.45, 0.55, 0.65, 0.75, 1.0, 1.25] {
                settings.stage_scale = scale;
                let (mut output, mut frame) = render(&settings, &mut drawer, dpi, None);
                if scale != 0.4 {
                    let (l, t, r, b) = *output.hit_snapshot.ui_rects_px.last()
                        .expect("小窝应在缩放后的第一帧继续展示");
                    assert!(((r - l) as f32 - 3.0 * dpi - expected_width).abs() <= 2.0);
                    assert!(((b - t) as f32 - 3.0 * dpi - expected_height).abs() <= 2.0);
                }
                for _ in 0..4 {
                    (output, frame) = render(&settings, &mut drawer, dpi, None);
                }
                let (left, top, right, bottom) = *output.hit_snapshot.ui_rects_px.last().unwrap();
                let hit_padding = 3.0 * dpi;
                assert!(
                    ((right - left) as f32 - hit_padding - expected_width).abs() <= 2.0
                        && ((bottom - top) as f32 - hit_padding - expected_height).abs() <= 2.0,
                    "小窝改变大小: {scale} / {dpi}, hit rect: {left} {top} {right} {bottom}"
                );

                let ppp = dpi * scale;
                let over_drawer = egui::pos2((left + right) as f32 / (2.0 * ppp), (top + bottom) as f32 / (2.0 * ppp));
                let all_actions_before = action_rects(&frame);
                for (index, rect) in all_actions_before.iter().enumerate() {
                    assert!(
                        all_actions_before[..index].iter().all(|other| !rect.intersects(*other)),
                        "小窝中有文字重叠: {theme:?}，{scale} / {dpi}"
                    );
                }
                for direction in [-6.0, 6.0] {
                    let (output, frame) = render(&settings, &mut drawer, dpi, Some((over_drawer, direction)));
                    assert!(!output.commands.iter().any(|c| matches!(c, StageCommand::ZoomPetAtPointer { .. })));
                    assert_eq!(action_rects(&frame), all_actions_before, "小窝内容不应随滚轮移动");
                }
            }
        }
    }

    drawer = None;
    for (scale, delta, expected) in [
        (0.65, 1.0, Some(70)),
        (0.65, -1.0, Some(60)),
        (0.4, 1.0, Some(45)),
        (0.4, -1.0, None),
        (1.0, 1.0, Some(105)),
        (1.0, 2.0, Some(110)),
        (1.0, -1.0, Some(95)),
        (1.25, 1.0, None),
    ] {
        settings.stage_scale = scale;
        let (output, _) = render(&settings, &mut drawer, 1.0, None);
        let (l, t, r, b) = output.hit_snapshot.cat_rect_px;
        let hit = (t..b).flat_map(|y| (l..r).map(move |x| (x, y))).find(|&(x, y)| {
            output.hit_snapshot.contains_cat_px(x, y, 0)
                && !output.hit_snapshot.contains_ui_or_prop_px(x, y)
        }).unwrap();
        let position = egui::pos2((hit.0 as f32 + 0.5) / scale, (hit.1 as f32 + 0.5) / scale);
        let (output, _) = render(&settings, &mut drawer, 1.0, Some((position, delta)));
        assert_eq!(output.commands.iter().find_map(|c| match c {
            StageCommand::ZoomPetAtPointer { percent, .. } => Some(*percent),
            _ => None,
        }), expected);

        for part in 1..=4 {
            let (output, _) = render(&settings, &mut drawer, 1.0, Some((position, -0.25)));
            let target = output.commands.iter().find_map(|cmd| match cmd {
                StageCommand::ZoomPetAtPointer { percent, .. } => Some(*percent),
                _ => None,
            });
            let expected = (scale > 0.40 && part == 4)
                .then_some(settings.stage_scale_percent() - 5);
            assert_eq!(target, expected, "滚轮零碎增量应累加为一格");
        }

        let backdrop = egui::pos2(2.0, 2.0);
        let (output, _) = render(&settings, &mut drawer, 1.0, Some((backdrop, delta)));
        assert!(!output.commands.iter().any(|c| matches!(c, StageCommand::ZoomPetAtPointer { .. })));
    }
}

#[cfg(windows)]
#[test]
fn repeated_wheel_zoom_preserves_desktop_and_dock_pivots() {
    use pawkit::app::CompanionApp;
    use pawkit::config::EdgeDock;
    use pawkit::shell::native_stage::{resolved_cat_screen_anchor, WORLD_GROUND_Y};
    use pawkit::ui::stage_view::StageCommand;

    let _guard = PEEKO_DATA_DIR_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let temp = std::env::temp_dir().join(format!("peeko-wheel-pivot-{}", std::process::id()));
    std::fs::create_dir_all(&temp).unwrap();
    let _restore = RestorePeekoDataDir::set(&temp);
    let ctx = egui::Context::default();
    let settings = Settings {
        stage_scale: 1.25,
        full_pos: Some([-1050.0, 220.0]),
        weather_enabled: false,
        wechat_flash_enabled: false,
        bluetooth_battery_remind: false,
        ..Settings::default()
    };
    let mut app = CompanionApp::new(&ctx, settings, false).unwrap();
    app.stage.behavior.x = 400.0;
    let work_area = (-1920, 0, 0, 1080);
    app.last_work_area_px = Some(work_area);

    let now = Local.with_ymd_and_hms(2026, 11, 15, 14, 0, 0).unwrap();
    let os_dpi = 1.5;
    let offset = egui::vec2(-46.0, -115.0);
    let zoom_steps = (40..125).step_by(5).rev().chain((45..=125).step_by(5));
    let anchor = |app: &CompanionApp| {
        let ppp = app.settings.stage_scale * os_dpi;
        let (x, y) = resolved_cat_screen_anchor(
            app.settings.full_pos, 400.0, false, ppp, work_area,
        );
        egui::pos2(x as f32, y as f32) + offset * ppp
    };
    let pivot = anchor(&app);
    for target in zoom_steps.clone() {
        let mut raw = egui::RawInput::default();
        raw.viewports.get_mut(&egui::ViewportId::ROOT).unwrap().native_pixels_per_point =
            Some(app.settings.stage_scale * os_dpi);
        let _ = ctx.run(raw, |_| {
            app.execute_command(now, StageCommand::ZoomPetAtPointer {
                percent: target,
                offset_from_anchor: offset,
            });
        });
        assert_eq!(app.settings.stage_scale_percent(), target);
        assert!(anchor(&app).distance(pivot) <= 2.0, "缩放累计移动了指针下的猫身");
    }

    // A previously clamped saved origin must start the next zoom at the visible cat.
    app.settings.full_pos = Some([-450.0, 220.0]);
    let old = resolved_cat_screen_anchor(app.settings.full_pos, 400.0, false, 1.875, work_area);
    let mut raw = egui::RawInput::default();
    raw.viewports.get_mut(&egui::ViewportId::ROOT).unwrap().native_pixels_per_point = Some(1.875);
    let _ = ctx.run(raw, |_| {
        app.execute_command(now, StageCommand::SetStageScalePercent(65));
    });
    let new = resolved_cat_screen_anchor(app.settings.full_pos, 400.0, false, 0.975, work_area);
    assert_eq!(old, new);
    assert_eq!(
        new.1,
        app.settings.full_pos.unwrap()[1].round() as i32 + (WORLD_GROUND_Y * 0.975).round() as i32,
    );

    for (edge, original, pinned) in [
        (EdgeDock::Left, [-1918.0, 460.0], 0),
        (EdgeDock::Right, [-2.0, 460.0], 0),
        (EdgeDock::Bottom, [-880.0, 1078.0], 1),
    ] {
        app.settings.stage_scale = 1.25;
        app.settings.edge_dock = Some(edge);
        app.settings.edge_dock_anchor_px = Some(original);
        let along = 1 - pinned;
        let pointer_offset = if along == 0 { offset.x } else { offset.y };
        let pivot = original[along] + pointer_offset * 1.25 * os_dpi;
        for target in zoom_steps.clone() {
            let mut raw = egui::RawInput::default();
            raw.viewports.get_mut(&egui::ViewportId::ROOT).unwrap().native_pixels_per_point =
                Some(app.settings.stage_scale * os_dpi);
            let _ = ctx.run(raw, |_| {
                app.execute_command(now, StageCommand::ZoomPetAtPointer {
                    percent: target,
                    offset_from_anchor: offset,
                });
            });
            let current = app.settings.edge_dock_anchor_px.unwrap();
            assert_eq!(current[pinned], original[pinned]);
            let cursor = current[along] + pointer_offset * app.settings.stage_scale * os_dpi;
            assert!((cursor - pivot).abs() <= 0.01, "{edge:?} 沿边位置改变");
        }
    }
}

#[test]
fn office_and_docked_health_actions_keep_the_pet_in_its_mode() {
    use pawkit::app::CompanionApp;
    use pawkit::config::PetDisplayMode;
    use pawkit::ui::stage_view::StageCommand;
    let _guard = PEEKO_DATA_DIR_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let temp = std::env::temp_dir().join(format!("pawkit-daily-only-{}", std::process::id()));
    std::fs::create_dir_all(&temp).unwrap();
    let _restore = RestorePeekoDataDir::set(&temp);
    let ctx = egui::Context::default();
    let mut app = CompanionApp::new(&ctx, Settings { weather_enabled:false, auto_schedule:false, ..Settings::default() }, false).unwrap();
    let now = Local::now();
    for mode in [PetDisplayMode::Office, PetDisplayMode::Docked] {
        app.execute_command(now, StageCommand::SetPetDisplayMode(mode));
        let drinks=app.daily.water_cups;
        for cmd in [StageCommand::DrinkWater, StageCommand::RequestStretch, StageCommand::RequestActivity(Activity::Drink),
            StageCommand::TriggerCatStretchOnly, StageCommand::RequestGroom] {
            app.execute_command(now,cmd);
        }
        assert_eq!(app.daily.water_cups,drinks+1);
        assert_eq!(app.settings.pet_display_mode(),mode);
        for _ in 0..120 {
            app.stage.step_frame(1.0/60.0,None,false);
            assert_eq!(app.stage.behavior.current,Activity::FrontSit);
            assert!(!matches!(app.stage.behavior.phase,Phase::Stretching | Phase::Grooming | Phase::Walking));
            assert!(app.stage.window_perch.is_none());
        }
    }
}

#[cfg(windows)]
#[test]
fn speech_bubbles_and_drawers_keep_50pct_physical_size_across_zooms() {
    use pawkit::config::{PawAnchorMode, PawVisibility};
    use pawkit::shell::native_stage::StageViewport;

    let paths = AssetPaths::discover().unwrap();
    let mut behavior = Behavior::new(88, Personality::Gentle);
    behavior.automatic = false;
    behavior.current = Activity::FrontSit;
    behavior.phase = Phase::Rest;
    behavior.set_compact_mode(true);
    behavior.x = 180.0;
    behavior.y = 286.0;
    let stage = StageEvaluator::new(Jb6Atlas::load(&paths).unwrap(), behavior);

    let now = Local.with_ymd_and_hms(2026, 11, 15, 14, 0, 0).unwrap();
    let weather = WeatherPairSnapshot::default();
    let mail = MailStatusSnapshot::default();
    let clipboard = SafeClipboardService::start(false, || {});
    let mut daily = DailyState::load("2026-11-15");

    let mut settings = Settings {
        compact_mode: true,
        office_mode: false,
        paw_anchor_mode: PawAnchorMode::TopFixed,
        paw_visibility: PawVisibility::Hidden,
        paw_reduce_motion: true,
        ..Settings::default()
    };

    let scales = [0.50_f32, 0.40, 0.65, 0.80, 1.00, 1.25];
    let sample_bubbles = [
        SpeechBubble {
            title: "微信收到消息".into(),
            body: String::new(),
            action_label: Some("查看".into()),
            action: Some(BubbleAction::OpenMessenger(None)),
            remaining_secs: 8.0,
            is_messenger_alert: true,
        },
        SpeechBubble {
            title: "该喝口温水啦~".into(),
            body: "进宝陪你小小抿一口补充水分".into(),
            action_label: Some("+ 喝一杯".into()),
            action: Some(BubbleAction::DrinkWater),
            remaining_secs: 8.0,
            is_messenger_alert: false,
        },
    ];

    // 1. 消息提醒气泡在 40%~125% 缩放与多 DPI 下物理像素宽高恒定等于 50% 缩放参考尺寸，且零遮挡猫耳
    for dpi in [1.0_f32, 1.5] {
        for template in &sample_bubbles {
            let mut baseline_px: Option<(f32, f32)> = None;
            for &scale in &scales {
                let ctx = egui::Context::default();
                pawkit::ui::theme::install_fonts_and_theme(&ctx);
                let mut renderer = StageRenderer::default();
                settings.stage_scale = scale;
                let vp = StageViewport::for_desktop(stage.behavior.x as f32, true, scale, true);
                renderer.viewport = Some(vp);
                let mut raw = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(vp.width, vp.height),
                    )),
                    ..Default::default()
                };
                raw.viewports
                    .entry(egui::ViewportId::ROOT)
                    .or_default()
                    .native_pixels_per_point = Some(dpi * scale);

                let mut drawer = None;
                let mut bubble = Some(template.clone());
                let mut last = None;
                for _ in 0..4 {
                    let _ = ctx.run(raw.clone(), |ctx| {
                        let out = renderer.render(
                            ctx, now, &stage, &settings, &mut daily, Pomodoro::Idle, 0.0, &weather,
                            &clipboard, &mail, &[], None, &[], None, None, &mut drawer, &mut bubble, None,
                        );
                        last = Some(out.hit_snapshot);
                    });
                }
                let snap = last.unwrap();
                let (l, t, r, b) = *snap.ui_rects_px.last().expect("bubble hit rect");
                let w_px = (r - l) as f32;
                let h_px = (b - t) as f32;
                let (_, cat_t, _, cat_b) = snap.cat_rect_px;
                let ear_top = cat_t
                    + ((cat_b - cat_t) as f32 * stage.current_mask.top_opaque_v().unwrap()).round()
                        as i32;
                assert!(
                    t >= 0 && b < ear_top,
                    "气泡越顶或遮挡猫耳: title={}, scale={scale}, dpi={dpi}, rect=({l},{t},{r},{b}), ear_top={ear_top}",
                    template.title
                );
                if let Some((bw, bh)) = baseline_px {
                    assert!(
                        (w_px - bw).abs() <= 6.0 * dpi && (h_px - bh).abs() <= 5.0 * dpi,
                        "消息提醒物理尺寸随缩放变化过大: title={}, scale={scale}, dpi={dpi}, got=({w_px:.1},{h_px:.1}) vs 50%_base=({bw:.1},{bh:.1})",
                        template.title
                    );
                } else {
                    baseline_px = Some((w_px, h_px));
                }
            }
        }
    }

    // 2. 所有桌宠互动抽屉（Bed / Bowl / Yarn）统一锁定在 50% 缩放参考物理宽度（226 display pt）
    for drawer_kind in [ActiveDrawer::Bed, ActiveDrawer::Bowl, ActiveDrawer::Yarn] {
        let dpi = 1.5_f32;
        let expected_w = 226.0 * dpi;
        for &scale in &scales {
            let ctx = egui::Context::default();
            pawkit::ui::theme::install_fonts_and_theme(&ctx);
            let mut renderer = StageRenderer::default();
            settings.stage_scale = scale;
            let vp = StageViewport::for_desktop(stage.behavior.x as f32, true, scale, true);
            renderer.viewport = Some(vp);
            let mut raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(vp.width, vp.height),
                )),
                ..Default::default()
            };
            raw.viewports
                .entry(egui::ViewportId::ROOT)
                .or_default()
                .native_pixels_per_point = Some(dpi * scale);

            let mut drawer = Some(drawer_kind);
            let mut bubble = None;
            let mut last = None;
            for _ in 0..4 {
                let _ = ctx.run(raw.clone(), |ctx| {
                    let out = renderer.render(
                        ctx, now, &stage, &settings, &mut daily, Pomodoro::Idle, 0.0, &weather,
                        &clipboard, &mail, &[], None, &[], None, None, &mut drawer, &mut bubble, None,
                    );
                    last = Some(out.hit_snapshot);
                });
            }
            let snap = last.unwrap();
            let (l, _t, r, _b) = *snap.ui_rects_px.last().expect("drawer hit rect");
            let w_px = (r - l) as f32 - 3.0 * dpi;
            assert!(
                (w_px - expected_w).abs() <= 3.0 * dpi,
                "抽屉 {drawer_kind:?} 物理宽度随缩放变化: scale={scale}, got={w_px:.1} vs expected={expected_w:.1}"
            );
        }
    }
}
