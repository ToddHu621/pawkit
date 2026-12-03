//! 对话气泡头顶避让与抽屉自动收起、防重叠、零裁剪及点击防误触护盾测试。

#[allow(unused_imports)]
use crate::common::*;

#[test]
fn speech_bubble_never_occludes_pet_head_across_all_poses_and_compact_mode() {
    let _data_dir_guard = PEEKO_DATA_DIR_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let temp_dir = std::env::temp_dir().join(format!("peeko-bubble-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&temp_dir);
    std::fs::create_dir_all(&temp_dir).unwrap();
    std::env::set_var("PEEKO_DATA_DIR", &temp_dir);

    let ctx = egui::Context::default();
    pawkit::ui::theme::install_fonts_and_theme(&ctx);

    let paths = AssetPaths::discover().unwrap();
    let atlas = Jb6Atlas::load(&paths).unwrap();
    let mut b = Behavior::new(2026, Personality::Gentle);
    b.automatic = false;
    let mut stage = StageEvaluator::new(atlas, b);

    let mut settings = Settings::default();
    settings.office_mode = false;
    settings.stage_scale = 1.0;
    settings.paw_anchor_mode = pawkit::config::PawAnchorMode::BesideCat;
    let mut daily = DailyState::load("2026-11-13");
    let weather = WeatherPairSnapshot::default();
    let clip_svc = SafeClipboardService::start(false, || {});
    let mail_snap = MailStatusSnapshot::default();
    let mut renderer = StageRenderer::default();
    let now = Local.with_ymd_and_hms(2026, 11, 13, 16, 0, 0).unwrap();

    for compact in [false, true] {
        settings.compact_mode = compact;
        stage.behavior.set_compact_mode(compact);
        for act in Activity::ALL {
            if compact && act == Activity::Stroll {
                continue;
            }
            stage.behavior.request(act);
            for _ in 0..6000 {
                if stage.behavior.phase == Phase::Rest && stage.behavior.current == act {
                    break;
                }
                stage.step_frame(1.0 / 60.0, None, false);
            }

            let mut active_drawer = None;
            let mut bubble = Some(SpeechBubble {
                title: "微信收到消息".into(),
                body: String::new(),
                action_label: Some("查看".into()),
                action: Some(BubbleAction::OpenMessenger(Some(UnreadItem {
                    client: MessengerClient::WeChat,
                    pid: 1234,
                    window: 12345,
                }))),
                remaining_secs: 8.0,
                is_messenger_alert: true,
            });

            // 连续两帧确保 egui Area pivot(CENTER_BOTTOM) 尺寸收敛到位
            let mut last_hit = None;
            for _ in 0..2 {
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
                    last_hit = Some(out.hit_snapshot);
                });
            }
            let snap = last_hit.unwrap();
            let bubble_rect_px = *snap
                .ui_rects_px
                .last()
                .expect("应生成头顶胶囊气泡命中框");
            let (cat_l, cat_t, _cat_r, cat_b) = snap.cat_rect_px;
            let top_v = stage.current_mask.top_opaque_v().unwrap();
            let cat_ear_top_px = cat_t + ((cat_b - cat_t) as f32 * top_v).round() as i32;

            println!(
                "[Bubble Geometry] compact={compact}, act={act:?}, bubble_rect={bubble_rect_px:?} (h={}), cat_ear_top_px={cat_ear_top_px}, cat_left={cat_l}",
                bubble_rect_px.3 - bubble_rect_px.1
            );

            assert!(
                bubble_rect_px.1 >= 0,
                "气泡顶部越出透明窗口上边界: compact={compact}, act={act:?}, rect={bubble_rect_px:?}"
            );
            assert!(
                bubble_rect_px.3 < cat_ear_top_px,
                "消息气泡遮挡了进宝头部！compact={compact}, act={act:?}, bubble_bottom={} >= ear_top={cat_ear_top_px}",
                bubble_rect_px.3
            );
            assert!(
                bubble_rect_px.3 - bubble_rect_px.1 <= 54,
                "极简消息胶囊高度应轻量紧凑 (<=54px): 实际 {}px",
                bubble_rect_px.3 - bubble_rect_px.1
            );
        }
    }

    let _ = std::fs::remove_dir_all(&temp_dir);
}

#[test]
fn drawer_auto_close_non_overlap_no_clipping_and_post_click_shield() {
    use pawkit::app::CompanionApp;
    use pawkit::shell::native_stage::{
        COMPACT_X_OFFSET, STAGE_Y_OFFSET, StageViewport, COMPACT_STAGE_H, COMPACT_STAGE_W,
    };
    use pawkit::ui::stage_view::StageCommand;

    fn collect_texts(shape: &egui::epaint::Shape, out: &mut Vec<(String, egui::Rect)>) {
        match shape {
            egui::epaint::Shape::Text(ts) => {
                out.push((ts.galley.text().to_string(), ts.visual_bounding_rect()));
            }
            egui::epaint::Shape::Vec(v) => {
                for s in v {
                    collect_texts(s, out);
                }
            }
            _ => {}
        }
    }

    fn extract_texts(full: &egui::FullOutput) -> Vec<(String, egui::Rect)> {
        let mut out = Vec::new();
        for cs in &full.shapes {
            collect_texts(&cs.shape, &mut out);
        }
        out
    }

    fn find_text_rect(texts: &[(String, egui::Rect)], needle: &str) -> Option<egui::Rect> {
        texts
            .iter()
            .find(|(t, _)| t.contains(needle))
            .map(|(_, r)| *r)
    }

    fn px_to_rect(r: (i32, i32, i32, i32), ppp: f32) -> egui::Rect {
        egui::Rect::from_min_max(
            egui::pos2(r.0 as f32 / ppp, r.1 as f32 / ppp),
            egui::pos2(r.2 as f32 / ppp, r.3 as f32 / ppp),
        )
    }

    let _data_dir_guard = PEEKO_DATA_DIR_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let temp_dir = std::env::temp_dir().join(format!(
        "peeko-drawer-ux-test-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&temp_dir);
    std::fs::create_dir_all(&temp_dir).unwrap();
    std::env::set_var("PEEKO_DATA_DIR", &temp_dir);

    let ppp = 1.0_f32;
    let scale = 0.65_f32;
    let sw_pt = COMPACT_STAGE_W;
    let sh_pt = COMPACT_STAGE_H;

    let make_raw = |events: Vec<egui::Event>| {
        let mut raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(sw_pt, sh_pt),
            )),
            events,
            ..Default::default()
        };
        raw.viewports
            .entry(egui::ViewportId::ROOT)
            .or_default()
            .native_pixels_per_point = Some(ppp);
        raw
    };

    let ctx = egui::Context::default();
    pawkit::ui::theme::install_fonts_and_theme(&ctx);

    let paths = AssetPaths::discover().unwrap();
    let atlas = Jb6Atlas::load(&paths).unwrap();
    let mut behavior = Behavior::new(77, Personality::Gentle);
    behavior.automatic = false;
    behavior.current = Activity::FrontSit;
    behavior.phase = Phase::Rest;
    behavior.set_compact_mode(true);
    behavior.x = 180.0;
    behavior.y = 286.0;
    let stage = StageEvaluator::new(atlas, behavior);

    let mut settings = Settings::default();
    settings.compact_mode = true;
    settings.office_mode = false;
    settings.stage_scale = scale;
    let mut daily = DailyState::load("2026-11-15");
    let weather = WeatherPairSnapshot::default();
    let clip_svc = SafeClipboardService::start(false, || {});
    clip_svc.lock().push("测试剪贴板复用内容", "15:30");
    let mail_snap = MailStatusSnapshot::default();
    let media_sample = MediaSnapshot {
        title: "很长很长的背景轻音乐曲目标题测试溢出截断".into(),
        artist: "Peeko Quartet".into(),
        source: "Spotify.exe".into(),
        playing: true,
        ..Default::default()
    };
    let bt_sample = [BtDevice {
        id: "AA11BB22CC33".into(),
        name: "LIFT".into(),
        battery: Some(40),
        kind: BtDeviceKind::Mouse,
        connected: true,
        ..Default::default()
    }];
    let now = Local.with_ymd_and_hms(2026, 11, 15, 14, 0, 0).unwrap();

    let mut renderer = StageRenderer::default();
    renderer.viewport = Some(StageViewport::for_desktop(
        stage.behavior.x as f32,
        true,
        scale,
        true,
    ));

    let cat_chest = egui::pos2(180.0, 286.0 + STAGE_Y_OFFSET - 75.0);

    // 1. 65% 缩放时验证互动动作与位置入口的布局。
    let mut active_drawer = Some(ActiveDrawer::Bed);
    let mut bubble: Option<SpeechBubble> = None;
    let mut bed_snap = None;
    let mut bed_full = None;
    for _ in 0..4 {
        let f = ctx.run(make_raw(vec![egui::Event::PointerMoved(cat_chest)]), |ctx| {
            let out = renderer.render(
                ctx,
                now,
                &stage,
                &settings,
                &mut daily,
                Pomodoro::Idle,
                960.0,
                &weather,
                &clip_svc,
                &mail_snap,
                &[],
                Some(&media_sample),
                &bt_sample,
                None,
                None,
                &mut active_drawer,
                &mut bubble,
                Some(cat_chest),
            );
            bed_snap = Some(out.hit_snapshot);
        });
        bed_full = Some(f);
    }
    let bed_snap = bed_snap.unwrap();
    let bed_full = bed_full.unwrap();
    assert!(
        !bed_snap.ui_rects_px.is_empty(),
        "65% 缩放下展开动作抽屉时应存在抽屉交互区域: {:?}",
        bed_snap.ui_rects_px
    );
    let drawer_rect = px_to_rect(*bed_snap.ui_rects_px.last().unwrap(), ppp);
    assert!(
        drawer_rect.min.y >= 0.0 && drawer_rect.max.y <= sh_pt,
        "抽屉必须完整位于视口内且不超顶/不裁底: drawer={drawer_rect:?}, sh_pt={sh_pt}"
    );

    let texts = extract_texts(&bed_full);
    let hdr_left = find_text_rect(&texts, "桌宠互动").expect("应渲染抽屉标题");
    let hdr_btn = find_text_rect(&texts, "⚙").expect("应渲染设置齿轮");
    assert!(
        hdr_left.max.x <= hdr_btn.min.x + 0.5,
        "顶栏标题不得与右侧设置按钮碰撞重叠: left={hdr_left:?}, btn={hdr_btn:?}"
    );
    for label in [
        "健康", "已喝一杯", "今日专注", "番茄钟与工具", "无线外设", "设置",
        "桌宠大小", "动作已固定", "自由陪伴", "恢复自由活动", "贴边停靠", "65%", "−", "+",
    ] {
        assert!(find_text_rect(&texts, label).is_none(), "桌宠互动不应展示「{label}」");
    }

    // 辅助闭包：真实按下并松开某个文案控件，并返回触发的全部 StageCommand
    let click_label = |ctx: &egui::Context,
                       renderer: &mut StageRenderer,
                       stage: &StageEvaluator,
                       settings: &Settings,
                       daily: &mut DailyState,
                       active_drawer: &mut Option<ActiveDrawer>,
                       bubble: &mut Option<SpeechBubble>,
                       texts: &[(String, egui::Rect)],
                       needle: &str|
     -> Vec<StageCommand> {
        let r = find_text_rect(texts, needle)
            .unwrap_or_else(|| panic!("未找到待点击文案: {needle}"));
        let pos = r.center();
        let mut all_cmds = Vec::new();
        for pressed in [true, false] {
            let events = vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ];
            let _ = ctx.run(make_raw(events), |ctx| {
                let mut out = renderer.render(
                    ctx,
                    now,
                    stage,
                    settings,
                    daily,
                    Pomodoro::Idle,
                    960.0,
                    &weather,
                    &clip_svc,
                    &mail_snap,
                    &[],
                    Some(&media_sample),
                    &bt_sample,
                    None,
                    None,
                    active_drawer,
                    bubble,
                    Some(pos),
                );
                all_cmds.append(&mut out.commands);
            });
        }
        all_cmds
    };

    let action_labels = Activity::ALL.into_iter().map(Activity::short_label)
        .chain(SittingAction::INTERACTIVE_MENU.into_iter().map(SittingAction::short_label))
        .chain(["互动动作", "端坐小动作", "舔爪洗脸", "伸个懒腰", "睡醒散步"]);
    for label in action_labels {
        let rect = find_text_rect(&texts, label)
            .unwrap_or_else(|| panic!("互动页应显示「{label}」"));
        assert!(drawer_rect.contains_rect(rect), "「{label}」应完整显示在互动页内");
    }
    let gear_cmds = click_label(
        &ctx, &mut renderer, &stage, &settings, &mut daily,
        &mut active_drawer, &mut bubble, &texts, "⚙",
    );
    assert!(gear_cmds.iter().any(|cmd| matches!(cmd, StageCommand::OpenSettings(Some(0)))));
    assert!(active_drawer.is_none(), "打开设置后应收起桌宠互动");
    active_drawer = Some(ActiveDrawer::Bed);

    // 验证桌宠互动顶栏右侧仅保留设置齿轮（无 × 关闭按钮），且点击左上角百宝袋图标可弹出胶囊并收起抽屉
    let d_s = 0.69 / settings.stage_scale;
    assert!(
        find_text_rect(&texts, "×").is_none(),
        "桌宠互动顶栏不应渲染 × 关闭按钮"
    );
    assert!(
        drawer_rect.max.x - hdr_btn.center().x < 32.0 * d_s,
        "桌宠互动顶栏右侧应仅保留设置齿轮、无 × 关闭按钮: drawer={drawer_rect:?}, gear={hdr_btn:?}"
    );
    let bag_orb_center = egui::pos2(
        hdr_left.min.x - (6.5 + 10.5) * d_s,
        hdr_btn.center().y,
    );
    assert!(
        drawer_rect.contains(bag_orb_center),
        "顶栏左上角百宝袋图标应位于抽屉内: drawer={drawer_rect:?}, orb={bag_orb_center:?}"
    );
    let mut bag_cmds = Vec::new();
    for pressed in [true, false] {
        let events = vec![
            egui::Event::PointerMoved(bag_orb_center),
            egui::Event::PointerButton {
                pos: bag_orb_center,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            },
        ];
        let _ = ctx.run(make_raw(events), |ctx| {
            let mut out = renderer.render(
                ctx,
                now,
                &stage,
                &settings,
                &mut daily,
                Pomodoro::Idle,
                960.0,
                &weather,
                &clip_svc,
                &mail_snap,
                &[],
                Some(&media_sample),
                &bt_sample,
                None,
                None,
                &mut active_drawer,
                &mut bubble,
                Some(bag_orb_center),
            );
            bag_cmds.append(&mut out.commands);
        });
    }
    assert!(
        bag_cmds.iter().any(|cmd| matches!(cmd, StageCommand::TogglePawPanel)),
        "点击左上角百宝袋图标应触发 TogglePawPanel: {bag_cmds:?}"
    );
    assert!(active_drawer.is_none(), "点击左上角百宝袋后应收起桌宠互动");
    active_drawer = Some(ActiveDrawer::Bed);

    let bed_cmds = click_label(
        &ctx,
        &mut renderer,
        &stage,
        &settings,
        &mut daily,
        &mut active_drawer,
        &mut bubble,
        &texts,
        "打个滚",
    );
    assert!(
        active_drawer.is_none(),
        "点击「打个滚」后动作抽屉应立即自动关闭"
    );
    assert!(
        bed_cmds
            .iter()
            .any(|c| matches!(c, StageCommand::RequestActivity(Activity::Roll))),
        "点击「打个滚」应发出切换 Roll 指令: {bed_cmds:?}"
    );

    active_drawer = Some(ActiveDrawer::Bowl);
    let mut bowl_full = None;
    for _ in 0..4 {
        bowl_full = Some(ctx.run(make_raw(vec![egui::Event::PointerMoved(cat_chest)]), |ctx| {
            renderer.render(
                ctx,
                now,
                &stage,
                &settings,
                &mut daily,
                Pomodoro::Idle,
                960.0,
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
                Some(cat_chest),
            );
        }));
    }
    let bowl_texts = extract_texts(&bowl_full.unwrap());
    let bowl_cmds = click_label(
        &ctx,
        &mut renderer,
        &stage,
        &settings,
        &mut daily,
        &mut active_drawer,
        &mut bubble,
        &bowl_texts,
        "+ 喝一杯",
    );
    assert!(active_drawer.is_none(), "点击「+ 喝一杯」后应自动关闭饮水抽屉");
    assert!(
        bowl_cmds
            .iter()
            .any(|c| matches!(c, StageCommand::DrinkWater)),
        "点击「+ 喝一杯」应发出 DrinkWater 指令"
    );

    renderer.yarn_subtab = 1;
    active_drawer = Some(ActiveDrawer::Yarn);
    let mut yarn_full = None;
    for _ in 0..4 {
        yarn_full = Some(ctx.run(make_raw(vec![egui::Event::PointerMoved(cat_chest)]), |ctx| {
            renderer.render(
                ctx,
                now,
                &stage,
                &settings,
                &mut daily,
                Pomodoro::Idle,
                960.0,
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
                Some(cat_chest),
            );
        }));
    }
    let yarn_texts = extract_texts(&yarn_full.unwrap());
    let yarn_cmds = click_label(
        &ctx,
        &mut renderer,
        &stage,
        &settings,
        &mut daily,
        &mut active_drawer,
        &mut bubble,
        &yarn_texts,
        "测试剪贴板复用内容",
    );
    assert!(active_drawer.is_none(), "点击剪贴板项复用后应自动关闭收纳抽屉");
    assert!(
        yarn_cmds
            .iter()
            .any(|c| matches!(c, StageCommand::NotifyCopied(_))),
        "点击剪贴板项应发出 NotifyCopied 轻量提示指令"
    );

    // 3. 右键进宝身体切换开关 Bed 抽屉（桌面已移除旧底部「动作」胶囊栏），且按下不提前关闭、松手稳稳切换
    renderer.clear_hover_grace();
    let cat_lower = egui::pos2(180.0, 286.0 + STAGE_Y_OFFSET - 32.0);
    let hover_full = ctx.run(
        make_raw(vec![egui::Event::PointerMoved(cat_chest)]),
        |ctx| {
            renderer.render(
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
                Some(cat_chest),
            );
        },
    );
    let hover_texts = extract_texts(&hover_full);
    assert!(
        find_text_rect(&hover_texts, "动作").is_none(),
        "桌面已移除底部 5 胶囊栏，悬停猫身不得出现「动作」胶囊"
    );
    // 第一次右键点击猫身打开 Bed 抽屉
    for pressed in [true, false] {
        let events = vec![
            egui::Event::PointerMoved(cat_lower),
            egui::Event::PointerButton {
                pos: cat_lower,
                button: egui::PointerButton::Secondary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            },
        ];
        let _ = ctx.run(make_raw(events), |ctx| {
            renderer.render(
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
                Some(cat_lower),
            );
        });
    }
    assert_eq!(active_drawer, Some(ActiveDrawer::Bed), "首次右键猫身应展开 Bed 抽屉");
    // 预热挂载
    for _ in 0..4 {
        let _ = ctx.run(
            make_raw(vec![egui::Event::PointerMoved(cat_lower)]),
            |ctx| {
                renderer.render(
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
                    Some(cat_lower),
                );
            },
        );
    }
    // 第二次右键点击猫身关闭：按下瞬间不提前收起，松手稳定变为 None
    let _ = ctx.run(
        make_raw(vec![
            egui::Event::PointerMoved(cat_lower),
            egui::Event::PointerButton {
                pos: cat_lower,
                button: egui::PointerButton::Secondary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ]),
        |ctx| {
            renderer.render(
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
                Some(cat_lower),
            );
        },
    );
    assert_eq!(
        active_drawer,
        Some(ActiveDrawer::Bed),
        "右键按下瞬间不应提前收起抽屉"
    );
    let _ = ctx.run(
        make_raw(vec![
            egui::Event::PointerMoved(cat_lower),
            egui::Event::PointerButton {
                pos: cat_lower,
                button: egui::PointerButton::Secondary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            },
        ]),
        |ctx| {
            renderer.render(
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
                Some(cat_lower),
            );
        },
    );
    assert!(
        active_drawer.is_none(),
        "右键松开后应稳稳关闭抽屉且不再重开"
    );

    // 4. 点击抽屉外猫咪身体收起抽屉：绝不误触发「喵了一声~」气泡
    active_drawer = Some(ActiveDrawer::Bed);
    bubble = None;
    let mut cat_click_snap = None;
    for _ in 0..4 {
        let _ = ctx.run(make_raw(vec![egui::Event::PointerMoved(cat_chest)]), |ctx| {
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
                Some(cat_chest),
            );
            cat_click_snap = Some(out.hit_snapshot);
        });
    }
    let mounted_rects = cat_click_snap.unwrap().ui_rects_px;
    let mounted_drawer = px_to_rect(*mounted_rects.last().unwrap(), ppp);
    // 取一只落在抽屉下方且命中猫咪剪影的点
    assert!(
        !mounted_drawer.expand(8.0).contains(cat_lower)
            && stage
                .near_cat([(cat_lower.x) as f64, (cat_lower.y - STAGE_Y_OFFSET) as f64])
                .0,
        "测试点 cat_lower={cat_lower:?} 应在抽屉之外并命中进宝身体: drawer={mounted_drawer:?}"
    );
    for pressed in [true, false] {
        let events = vec![
            egui::Event::PointerMoved(cat_lower),
            egui::Event::PointerButton {
                pos: cat_lower,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            },
        ];
        let _ = ctx.run(make_raw(events), |ctx| {
            renderer.render(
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
                Some(cat_lower),
            );
        });
    }
    assert!(active_drawer.is_none(), "点在抽屉外猫咪身上应立即收起抽屉");
    assert!(
        bubble.is_none(),
        "点在猫身上用于收起抽屉的这一击不得顺带弹出喵叫气泡: {bubble:?}"
    );

    // 5. CompanionApp 完整闭环：抽屉打开与关闭后静止光标护盾期间，绝不触发 PetHead / 显露悬停条
    let _ = pawkit::shell::native_stage::take_foreground_changed();
    let _ = pawkit::shell::native_stage::take_outside_drawer_dismiss();
    let app_ctx = egui::Context::default();
    let mut app_settings = Settings::default();
    app_settings.compact_mode = true;
    app_settings.office_mode = false;
    app_settings.stage_scale = scale;
    app_settings.auto_schedule = false;
    app_settings.offwork_remind_enabled = false;
    app_settings.water_enabled = false;
    app_settings.sedentary_enabled = false;
    app_settings.system_status_remind = false;
    app_settings.wechat_flash_enabled = false;
    app_settings.bluetooth_battery_remind = false;
    app_settings.weather_enabled = false;
    app_settings.paw_visibility = pawkit::config::PawVisibility::Hidden;
    let mut app = CompanionApp::new(&app_ctx, app_settings, false).unwrap();
    app.last_work_area_px = Some((0, 0, 1920, 1040));
    app.stage.behavior.x = 140.0;
    app.stage.behavior.y = 286.0;
    app.stage.behavior.current = Activity::FrontSit;
    app.stage.behavior.desired = Activity::FrontSit;
    app.stage.behavior.phase = Phase::Rest;
    app.stage.behavior.active_sitting_action = None;
    app.notify_queue.dismiss_active();
    app.bubble = None;
    app.active_drawer = Some(ActiveDrawer::Bed);

    let ox = COMPACT_X_OFFSET;
    let head_win = egui::pos2(
        app.stage.behavior.x as f32 + ox,
        app.stage.behavior.y as f32 + STAGE_Y_OFFSET - 115.0,
    );
    let mut app_full = None;
    for _ in 0..4 {
        app_full = Some(app_ctx.run(make_raw(vec![egui::Event::PointerMoved(head_win)]), |ctx| {
            let _ = app.update_frame(ctx, Some(head_win), false);
        }));
    }
    assert_ne!(
        app.stage.behavior.active_sitting_action,
        Some(SittingAction::PetHead),
        "抽屉打开期间静止悬停头顶不得触发顺毛 PetHead"
    );
    assert!(!app.stage.hand_visible, "抽屉打开期间不得显示猫爪手形光标");

    // 从当前抽屉内找一枚落进 near_cat 热区的动作芯片点击关闭，并在原地静止停留光标
    let app_texts = extract_texts(&app_full.unwrap());
    let open_vp = app.renderer.viewport.expect("open viewport");
    let chip_pos = [
        "慢眨眼",
        "正面端坐",
        "舔爪洗脸",
        "打个滚",
        "趴着陪我",
        "地上睡",
        "慢慢散步",
        "去喝水",
        "睡醒散步",
        "回窝睡",
        "去吃饭",
        "玩毛线球",
        "喝水",
    ]
    .iter()
    .filter_map(|lbl| find_text_rect(&app_texts, lbl).map(|r| r.center()))
    .find(|pos| {
        let stage_pt = [
            (pos.x - (ox - open_vp.cam_x)) as f64,
            (pos.y - (STAGE_Y_OFFSET - open_vp.cam_y)) as f64,
        ];
        app.stage.near_cat(stage_pt).0
    })
    .unwrap_or_else(|| panic!(
        "抽屉中至少应有一枚芯片投影落在猫身命中区内: x={}, y={}, vp={open_vp:?}, texts={app_texts:?}",
        app.stage.behavior.x, app.stage.behavior.y
    ));

    for pressed in [true, false] {
        let events = vec![
            egui::Event::PointerMoved(chip_pos),
            egui::Event::PointerButton {
                pos: chip_pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            },
        ];
        let _ = app_ctx.run(make_raw(events), |ctx| {
            let _ = app.update_frame(ctx, Some(chip_pos), false);
        });
    }
    assert!(app.active_drawer.is_none(), "CompanionApp 点击抽屉动作芯片应关闭抽屉");
    assert!(
        app.renderer.suppress_hover_ui,
        "关闭瞬间应立即激活 post_drawer_shield 抑制悬停 UI"
    );

    // 首帧闭合前 viewport 仍为 open_vp，故先按 chip_pos 喂入一帧完成 open_vp -> closed_vp 过渡，再锁定 stationary_pos
    let mut step0_out = None;
    let _ = app_ctx.run(make_raw(vec![egui::Event::PointerMoved(chip_pos)]), |ctx| {
        step0_out = Some(app.update_frame(ctx, Some(chip_pos), false).0);
    });
    let step0_out = step0_out.unwrap();
    assert!(app.renderer.suppress_hover_ui, "首帧过渡期静止护盾应持续生效");
    assert!(
        step0_out.hit_snapshot.ui_rects_px.is_empty(),
        "首帧过渡期底部悬停胶囊栏不应自动重现: {:?}",
        step0_out.hit_snapshot.ui_rects_px
    );
    assert_ne!(
        app.stage.behavior.active_sitting_action,
        Some(SittingAction::PetHead),
        "首帧过渡期原地光标绝不可立即抢断刚点的动作"
    );
    assert!(!app.stage.hand_visible, "首帧过渡期不得亮出猫爪手形");

    let closed_vp = app.renderer.viewport.expect("closed viewport");
    let stationary_pos = egui::pos2(
        chip_pos.x + (open_vp.cam_x - closed_vp.cam_x),
        chip_pos.y + (open_vp.cam_y - closed_vp.cam_y),
    );
    for _ in 0..3 {
        let mut out_opt = None;
        let _ = app_ctx.run(make_raw(vec![egui::Event::PointerMoved(stationary_pos)]), |ctx| {
            out_opt = Some(app.update_frame(ctx, Some(stationary_pos), false).0);
        });
        let out = out_opt.unwrap();
        assert!(
            app.renderer.suppress_hover_ui,
            "关闭后原地未移动光标时，静止护盾应持续生效"
        );
        assert!(
            out.hit_snapshot.ui_rects_px.is_empty(),
            "静止护盾生效期间底部悬停胶囊栏不应自动重现: {:?}",
            out.hit_snapshot.ui_rects_px
        );
        assert_ne!(
            app.stage.behavior.active_sitting_action,
            Some(SittingAction::PetHead),
            "静止护盾期间原地光标绝不可立即抢断刚点的动作"
        );
        assert!(!app.stage.hand_visible, "静止护盾期间不得亮出猫爪手形");
    }

    // 等待越过最短去抖窗并移动光标，验证护盾解除后仍尊重当前动作。
    std::thread::sleep(Duration::from_millis(160));
    let head_after_close = egui::pos2(
        app.stage.behavior.x as f32 + ox - closed_vp.cam_x,
        app.stage.behavior.y as f32 + STAGE_Y_OFFSET - closed_vp.cam_y - 115.0,
    );
    let chest_after_close = egui::pos2(head_after_close.x, head_after_close.y + 40.0);
    let moved_head = if head_after_close.distance(stationary_pos) >= 18.0 {
        head_after_close
    } else {
        chest_after_close
    };
    let mut final_out = None;
    for _ in 0..2 {
        let _ = app_ctx.run(
            make_raw(vec![egui::Event::PointerMoved(moved_head)]),
            |ctx| {
                final_out = Some(app.update_frame(ctx, Some(moved_head), false).0);
            },
        );
    }
    assert!(
        !app.renderer.suppress_hover_ui,
        "明确移动光标超过阈值后，post_drawer_shield 应立刻解除"
    );
    assert!(final_out.is_some());
    if app.stage.behavior.phase != Phase::Rest {
        assert!(!app.stage.hand_visible, "鼠标移回猫身后，正在播放的动作仍应继续");
    }

    let _ = std::fs::remove_dir_all(&temp_dir);
    println!(
        "[DrawerUX] verified 65% zero-clipping & non-overlap, Bed/Bowl/Yarn auto-close, pill toggle, cat-click dismiss without meow, and PetHead post-drawer shield!"
    );
}
