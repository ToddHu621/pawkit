//! 音乐进度拖拽、音量控制、百宝袋事件优先级与只读进度条提示测试。
#[allow(unused_imports)]
use crate::common::*;

#[test]
fn paw_music_seek_volume_and_treasure_bag_events_work_end_to_end() {
    let mut settings = Settings::default();
    assert!(
        settings.paw_treasure_bag_events,
        "百宝袋事件图标切换应默认开启"
    );
    settings.paw_anchor_mode = pawkit::config::PawAnchorMode::TopFixed;
    settings.paw_default_tab = pawkit::config::PawTab::Music;
    settings.desktop_skin = pawkit::config::DesktopSkinPreset::ClassicBlack;
    settings.calendar_enabled = true;
    settings.sedentary_mins = 45;

    let now = Local::now();
    let now_unix = now.timestamp();
    let clip_svc = SafeClipboardService::start(false, || {});
    let weather = WeatherPairSnapshot::default();
    let daily = DailyState::default();

    // 1. 验证猫爪百宝袋优先级：日程临近 > 最新到达通讯软件 > 饮水/久坐 > 常态猫爪；多事件仅非数字圆点，不暴露敏感内容
    let unreads = vec![
        UnreadItem::unidentified(MessengerClient::Qq),
        UnreadItem::unidentified(MessengerClient::WeChat),
    ];
    let cal_imminent = pawkit::assist::calendar::CalendarSnapshot {
        status: pawkit::assist::calendar::CalendarConnectionStatus::ConnectedLocal,
        events: vec![pawkit::assist::calendar::CalendarEvent {
            uid: "evt-1".into(),
            title: "机密季度财报会：张三参会".into(),
            start_unix: now_unix + 300,
            end_unix: Some(now_unix + 3600),
            location: "3F-A".into(),
            source: pawkit::assist::calendar::CalendarSource::LocalJson,
            all_day: false,
            reminder_mins: Some(10),
            remind_at_start: false,
            meeting_provider: Default::default(),
            origin_key: None,
            created_by: None,
            user_modified: false,
        }],
        ..Default::default()
    };

    let bag_cal = pawkit::ui::paw_panel::resolve_paw_bag_summary(
        &settings,
        now,
        0.0,
        &[],
        Some(&cal_imminent),
        &unreads,
        Some(pawkit::ui::stage_view::BubbleKind::Hydration),
        false,
        false,
    );
    assert_eq!(bag_cal.icon, pawkit::ui::theme::PawBagIcon::Calendar);
    assert!(bag_cal.has_more_dot, "日程与微信/饮水并存时应展示非数字圆点");
    assert!(
        !bag_cal.hover_tooltip.contains("财报") && !bag_cal.hover_tooltip.contains("张三"),
        "百宝袋悬停文案绝不能泄漏会议标题: {}",
        bag_cal.hover_tooltip
    );

    let bag_msg = pawkit::ui::paw_panel::resolve_paw_bag_summary(
        &settings,
        now,
        0.0,
        &[],
        None,
        &unreads,
        None,
        false,
        false,
    );
    assert_eq!(
        bag_msg.icon,
        pawkit::ui::theme::PawBagIcon::WeChat,
        "多个通讯软件未读时应切至最新到达的微信图标"
    );
    assert!(bag_msg.has_more_dot, "QQ 与微信并存时应亮起小圆点");
    assert!(
        !bag_msg.hover_tooltip.contains('2'),
        "百宝袋提示绝不应把账号数渲染成未读条数数字: {}",
        bag_msg.hover_tooltip
    );

    let bag_sedentary = pawkit::ui::paw_panel::resolve_paw_bag_summary(
        &settings,
        now,
        50.0 * 60.0,
        &[],
        None,
        &[],
        None,
        false,
        true,
    );
    assert_eq!(bag_sedentary.icon, pawkit::ui::theme::PawBagIcon::Sedentary);
    assert!(!bag_sedentary.has_more_dot);

    // 关闭开关后一律恢复常态猫爪
    let mut off_settings = settings.clone();
    off_settings.paw_treasure_bag_events = false;
    let bag_disabled = pawkit::ui::paw_panel::resolve_paw_bag_summary(
        &off_settings,
        now,
        50.0 * 60.0,
        &[],
        Some(&cal_imminent),
        &unreads,
        Some(pawkit::ui::stage_view::BubbleKind::Hydration),
        false,
        false,
    );
    assert_eq!(bag_disabled.icon, pawkit::ui::theme::PawBagIcon::Paw);
    assert!(bag_disabled.items.is_empty());

    use pawkit::assist::lyrics::{LyricLine, LyricsDoc, LyricsSnapshot, SyncState};
    use pawkit::config::PawTab;
    use pawkit::shell::env_sense::MediaTransport;
    use pawkit::shell::native_stage::{resolve_top_paw_canvas, MonitorWorkArea};
    use pawkit::ui::{paw_panel::{PawFrameOutput, PawPanelState, TopFixedPawInput}, stage_view::StageCommand};

    settings.lyrics_enabled = true;
    settings.paw_reduce_motion = true;
    let placement = resolve_top_paw_canvas(0.5, None, &[MonitorWorkArea {
        index: 0, work_area: (0, 0, 1920, 1040), scale_factor_x100: 100, primary: true,
    }]);
    let mut media = MediaSnapshot {
        title: "窗边电台".into(),
        artist: "虚拟乐团".into(),
        source: "VirtualPlayer.exe".into(),
        playing: true,
        playback_state: pawkit::shell::env_sense::MediaPlaybackState::Playing,
        position_secs: 40.0,
        duration_secs: 200.0,
        has_timeline: true,
        can_seek: true,
        volume: Some((64, false)),
        ..Default::default()
    };
    let lyrics_for = |media: &MediaSnapshot, lines: &[(f32, &str)]| LyricsSnapshot {
        track_key: media.track_key(),
        sync_state: SyncState::Synced,
        doc: Some(LyricsDoc {
            synced: true,
            source_label: "虚拟音轨".into(),
            instrumental: false,
            lines: lines.iter().map(|&(time_secs, line)| LyricLine {
                time_secs, text: line.into(), translation: None,
            }).collect(),
            ..Default::default()
        }),
        ..Default::default()
    };
    let lyrics = lyrics_for(&media, &[
        (38.0, "从副歌开始唱"),
        (149.9, "拖到这一句"),
        (151.0, "继续唱下一句"),
    ]);
    let ctx = egui::Context::default();
    pawkit::ui::theme::install_fonts_and_theme(&ctx);
    let mut panel = PawPanelState::default();
    panel.open_with_tab(Some(PawTab::Music), PawTab::Music);
    let mut daily_mut = daily;
    let mut render = |panel: &mut PawPanelState, media: &MediaSnapshot, lyrics: &LyricsSnapshot,
                      events: Vec<egui::Event>, cursor, pointer_pressed, pointer_down| {
        let mut output = PawFrameOutput::default();
        let frame = ctx.run(egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO, egui::vec2(placement.win_w_pt, placement.win_h_pt),
            )),
            events,
            ..Default::default()
        }, |ctx| {
            output = panel.render_top_fixed(ctx, TopFixedPawInput {
                now, settings: &settings, daily: &mut daily_mut, pomo: Pomodoro::Idle,
                sedentary_secs: 0.0, weather: &weather, clip_svc: &clip_svc, recent_otps: &[],
                media: Some(media), lyrics: Some(lyrics), calendar: None, unreads: &unreads,
                active_bubble_kind: None, gesture_owns_click: false, is_top_fixed_mode: true,
                top_presents: true, placement, cursor_in_window: cursor, pointer_pressed,
                pointer_down, dt_anim: 1.0 / 60.0, life_time: 1.0,
            });
        });
        (frame, output)
    };
    let pointer_button = |pos, pressed| vec![
        egui::Event::PointerMoved(pos),
        egui::Event::PointerButton {
            pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE,
        },
    ];
    let visible_text = |frame: &egui::FullOutput| {
        let mut visible = Vec::new();
        for shape in &frame.shapes {
            let mut texts = Vec::new();
            test_collect_texts_rec(&shape.shape, &mut texts);
            visible.extend(texts.into_iter().filter(|(_, bounds)| {
                shape.clip_rect.expand(0.8).contains_rect(*bounds)
            }));
        }
        visible
    };
    let has_text = |frame: &egui::FullOutput, label: &str| {
        visible_text(frame).iter().any(|(text, _)| text == label)
    };
    let transport = |output: PawFrameOutput| -> Vec<MediaTransport> {
        output.commands.into_iter().filter_map(|command| match command {
            StageCommand::MediaControl(control) => Some(control),
            _ => None,
        }).collect()
    };

    for _ in 0..2 {
        render(&mut panel, &media, &lyrics, vec![], None, false, false);
    }
    let (frame, _) = render(&mut panel, &media, &lyrics, vec![], None, false, false);
    assert!(has_text(&frame, "从副歌开始唱"));
    assert!(!has_text(&frame, "百宝袋提醒"));
    let visible = visible_text(&frame);
    let elapsed = visible.iter().find(|(text, _)| text == "00:40").unwrap_or_else(|| {
        let raw = frame.shapes.iter().filter_map(|shape| match &shape.shape {
            egui::Shape::Text(text) => Some((text.galley.text(), text.visual_bounding_rect(), shape.clip_rect)),
            _ => None,
        }).collect::<Vec<_>>();
        panic!("播放时间应完整显示，文字={raw:?}");
    }).1;
    let rail_color = pawkit::ui::theme::DesktopSkinPalette::classic_black().rail_track;
    let rail = frame.shapes.iter().find_map(|clipped| match &clipped.shape {
        egui::Shape::Rect(shape)
            if shape.fill == rail_color
                && shape.rect.width() > 150.0
                && shape.rect.center().y < elapsed.center().y => Some(shape.rect),
        _ => None,
    }).expect("玄墨纯黑主题的进度条应显示在时间上方");
    let seek_y = rail.center().y - 9.0;
    let seek_start = egui::pos2(rail.left() + rail.width() * 0.2, seek_y);
    let seek_end = egui::pos2(rail.left() + rail.width() * 0.75, seek_y);
    render(&mut panel, &media, &lyrics, pointer_button(seek_start, true), Some(seek_start), true, true);
    let (_, commands) = render(
        &mut panel, &media, &lyrics, vec![egui::Event::PointerMoved(seek_end)], Some(seek_end), false, true,
    );
    assert!(transport(commands).is_empty(), "拖动期间只预览");
    let (preview, _) = render(&mut panel, &media, &lyrics, vec![], Some(seek_end), false, true);
    assert!(has_text(&preview, "拖到这一句"), "拖动时歌词应跟随预览位置");
    let (_, commands) = render(
        &mut panel, &media, &lyrics, pointer_button(seek_end, false), Some(seek_end), false, false,
    );
    let controls = transport(commands);
    let &[MediaTransport::Seek(seek_secs)] = controls.as_slice() else {
        panic!("松手应只提交一次 Seek: {controls:?}");
    };
    assert!((seek_secs - 150.0).abs() < 0.1);
    media.position_secs = seek_secs;
    let (ack, _) = render(&mut panel, &media, &lyrics, vec![], None, false, false);
    assert!(has_text(&ack, "拖到这一句"));
    media.position_secs = seek_secs + 1.3;
    let (progressed, _) = render(&mut panel, &media, &lyrics, vec![], None, false, false);
    assert!(has_text(&progressed, "继续唱下一句"), "播放器确认跳转后不应继续锁在预览歌词上");

    let volume = visible_text(&progressed).into_iter().find(|(text, _)| text == "64%")
        .expect("音量控件应完整显示").1.center();
    for pressed in [true, false] {
        render(&mut panel, &media, &lyrics, pointer_button(volume, pressed), Some(volume), pressed, pressed);
    }
    assert!(panel.music_volume_open);
    let (volume_frame, _) = render(&mut panel, &media, &lyrics, vec![], None, false, false);
    let text = visible_text(&volume_frame);
    let mute = text.iter().find(|(text, _)| text == "静音").expect("静音按钮应完整显示").1.center();
    let bottom_pct = text.iter().filter(|(text, _)| text == "64%")
        .map(|(_, bounds)| *bounds)
        .max_by(|a, b| a.top().total_cmp(&b.top())).unwrap();
    assert!(bottom_pct.center().y > volume.y);
    let slider = egui::pos2(mute.x + (bottom_pct.left() - mute.x) * 0.85, mute.y);
    render(&mut panel, &media, &lyrics, pointer_button(slider, true), Some(slider), true, true);
    let (_, commands) = render(
        &mut panel, &media, &lyrics, pointer_button(slider, false), Some(slider), false, false,
    );
    let controls = transport(commands);
    let &[MediaTransport::SetVolume(percent)] = controls.as_slice() else {
        panic!("音量滑条应发送 SetVolume: {controls:?}");
    };
    assert!((70..=100).contains(&percent));
    media.volume = Some((percent, false));
    let (new_volume, _) = render(&mut panel, &media, &lyrics, vec![], None, false, false);
    assert!(has_text(&new_volume, &format!("{percent}%")));
    render(&mut panel, &media, &lyrics, pointer_button(mute, true), Some(mute), true, true);
    let (_, commands) = render(
        &mut panel, &media, &lyrics, pointer_button(mute, false), Some(mute), false, false,
    );
    assert_eq!(transport(commands), [MediaTransport::SetMute(true)]);

    let (frame, _) = render(&mut panel, &media, &lyrics, vec![], None, false, false);
    let vis_texts = visible_text(&frame);
    let lyric_btn_r = vis_texts
        .iter()
        .find(|(t, _)| t == "歌词")
        .expect("歌词按钮应正常显示")
        .1;
    assert!(!has_text(&frame, "岛上歌词"));
    fn collect_transport_paths(
        shape: &egui::Shape,
        min_x: f32,
        max_x: f32,
        row_y: f32,
        out: &mut Vec<egui::Rect>,
    ) {
        match shape {
            egui::Shape::Path(path) => {
                let b = path.visual_bounding_rect();
                if (b.center().y - row_y).abs() < 10.0
                    && b.center().x > min_x
                    && b.center().x < max_x
                {
                    out.push(b);
                }
            }
            egui::Shape::Vec(v) => {
                for s in v {
                    collect_transport_paths(s, min_x, max_x, row_y, out);
                }
            }
            _ => {}
        }
    }
    let mut transport_paths = Vec::new();
    for cs in &frame.shapes {
        collect_transport_paths(
            &cs.shape,
            lyric_btn_r.right() + 6.0,
            volume.x - 28.0,
            lyric_btn_r.center().y,
            &mut transport_paths,
        );
    }
    let next = transport_paths
        .iter()
        .max_by(|a, b| a.center().x.total_cmp(&b.center().x))
        .expect("下一首纯矢量播控按钮应正常显示")
        .center();
    render(&mut panel, &media, &lyrics, pointer_button(next, true), Some(next), true, true);
    let (_, commands) = render(
        &mut panel, &media, &lyrics, pointer_button(next, false), Some(next), false, false,
    );
    assert_eq!(transport(commands), [MediaTransport::Next]);
    media.title = "下一站下雨".into();
    media.position_secs = 8.0;
    let (switching, _) = render(&mut panel, &media, &lyrics, vec![], None, false, false);
    assert!(has_text(&switching, "下一站下雨"));
    assert!(!has_text(&switching, "继续唱下一句"));
    let new_lyrics = lyrics_for(&media, &[(4.0, "雨滴落在窗上")]);
    let (switched, output) = render(&mut panel, &media, &new_lyrics, vec![], None, false, false);
    assert!(has_text(&switched, "雨滴落在窗上"));

    assert!(panel.open, "音乐面板保持展开");
    let sidebar = output.interactive_rects.into_iter()
        .max_by(|a, b| a.height().total_cmp(&b.height()))
        .filter(|rect| rect.height() > 100.0)
        .expect("音乐面板应提供可点击区域");
    assert!(!switched.shapes.iter().any(|shape| match &shape.shape {
        egui::Shape::Rect(rect) => rect.rect.width() <= 14.0
            && rect.rect.height() > 26.0
            && (0.0..=16.0).contains(&(sidebar.right() - rect.rect.right()))
            && sidebar.contains_rect(rect.rect),
        _ => false,
    }), "展开音量后右侧不应出现滚动条");
}

#[test]
fn music_timeline_seek_fast_drag_timestamp_guard_and_readonly_hover_hint() {
    use pawkit::config::{DesktopSkinPreset, PawAnchorMode, PawTab};
    use pawkit::shell::env_sense::{MediaPlaybackState, MediaTransport};
    use pawkit::shell::native_stage::{resolve_top_paw_canvas, MonitorWorkArea};
    use pawkit::ui::{
        paw_panel::{PawFrameOutput, PawPanelState, TopFixedPawInput},
        stage_view::StageCommand,
    };

    fn collect_circles_rec(shape: &egui::Shape, out: &mut Vec<(egui::Pos2, f32)>) {
        match shape {
            egui::Shape::Circle(c) => out.push((c.center, c.radius)),
            egui::Shape::Vec(v) => {
                for s in v {
                    collect_circles_rec(s, out);
                }
            }
            _ => {}
        }
    }

    let settings = Settings {
        stage_scale: 1.0,
        paw_anchor_mode: PawAnchorMode::TopFixed,
        paw_default_tab: PawTab::Music,
        desktop_skin: DesktopSkinPreset::ClassicBlack,
        lyrics_enabled: true,
        paw_reduce_motion: true,
        ..Settings::default()
    };

    let now = Local::now();
    let clip_svc = SafeClipboardService::start(false, || {});
    let weather = WeatherPairSnapshot::default();
    let mut daily = DailyState::default();
    let placement = resolve_top_paw_canvas(
        0.5,
        None,
        &[MonitorWorkArea {
            index: 0,
            work_area: (0, 0, 1920, 1040),
            scale_factor_x100: 100,
            primary: true,
        }],
    );

    let ctx = egui::Context::default();
    pawkit::ui::theme::install_fonts_and_theme(&ctx);
    let mut panel = PawPanelState::default();
    panel.open_with_tab(Some(PawTab::Music), PawTab::Music);

    let mut render = |panel: &mut PawPanelState,
                      media: &MediaSnapshot,
                      events: Vec<egui::Event>,
                      cursor: Option<egui::Pos2>,
                      pointer_pressed: bool,
                      pointer_down: bool| {
        let mut output = PawFrameOutput::default();
        let frame = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(placement.win_w_pt, placement.win_h_pt),
                )),
                events,
                ..Default::default()
            },
            |ctx| {
                output = panel.render_top_fixed(
                    ctx,
                    TopFixedPawInput {
                        now,
                        settings: &settings,
                        daily: &mut daily,
                        pomo: Pomodoro::Idle,
                        sedentary_secs: 0.0,
                        weather: &weather,
                        clip_svc: &clip_svc,
                        recent_otps: &[],
                        media: Some(media),
                        lyrics: None,
                        calendar: None,
                        unreads: &[],
                        active_bubble_kind: None,
                        gesture_owns_click: false,
                        is_top_fixed_mode: true,
                        top_presents: true,
                        placement,
                        cursor_in_window: cursor,
                        pointer_pressed,
                        pointer_down,
                        dt_anim: 1.0 / 60.0,
                        life_time: 1.0,
                    },
                );
            },
        );
        (frame, output)
    };
    let pointer_button = |pos: egui::Pos2, pressed: bool| {
        vec![
            egui::Event::PointerMoved(pos),
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            },
        ]
    };
    let visible_text = |frame: &egui::FullOutput| {
        let mut visible = Vec::new();
        for shape in &frame.shapes {
            let mut texts = Vec::new();
            test_collect_texts_rec(&shape.shape, &mut texts);
            visible.extend(texts.into_iter().filter(|(_, bounds)| {
                shape.clip_rect.expand(0.8).contains_rect(*bounds)
            }));
        }
        visible
    };
    let transport = |output: PawFrameOutput| -> Vec<MediaTransport> {
        output
            .commands
            .into_iter()
            .filter_map(|command| match command {
                StageCommand::MediaControl(control) => Some(control),
                _ => None,
            })
            .collect()
    };

    // 1. can_seek == true：首帧按下立即吸附预览、两帧快拖（press -> move+release）不丢 Seek、单击正常 Seek、拖时间戳区不触发切歌/音量手势
    let seekable = MediaSnapshot {
        title: "窗边电台".into(),
        artist: "虚拟乐团".into(),
        source: "Spotify.exe".into(),
        playing: true,
        playback_state: MediaPlaybackState::Playing,
        position_secs: 40.0,
        duration_secs: 200.0,
        has_timeline: true,
        can_seek: true,
        volume: Some((64, false)),
        ..Default::default()
    };
    for _ in 0..2 {
        render(&mut panel, &seekable, vec![], None, false, false);
    }
    let (base_frame, _) = render(&mut panel, &seekable, vec![], None, false, false);
    let base_texts = visible_text(&base_frame);
    let elapsed_rect = base_texts
        .iter()
        .find(|(t, _)| t == "00:40")
        .expect("应显示当前播放时间 00:40")
        .1;
    assert!(
        base_texts.iter().any(|(t, _)| t == "-02:40"),
        "应显示剩余时间 -02:40"
    );
    let rail_color = pawkit::ui::theme::DesktopSkinPalette::classic_black().rail_track;
    let rail = base_frame
        .shapes
        .iter()
        .find_map(|clipped| match &clipped.shape {
            egui::Shape::Rect(shape)
                if shape.fill == rail_color
                    && shape.rect.width() > 150.0
                    && shape.rect.center().y < elapsed_rect.center().y =>
            {
                Some(shape.rect)
            }
            _ => None,
        })
        .expect("应绘制进度轨");
    let mut seekable_circles = Vec::new();
    for clipped in &base_frame.shapes {
        collect_circles_rec(&clipped.shape, &mut seekable_circles);
    }
    assert!(
        seekable_circles.iter().any(|&(c, r)| {
            (c.y - rail.center().y).abs() < 4.0
                && c.x >= rail.left() - 6.0
                && c.x <= rail.right() + 6.0
                && r <= 6.0
        }),
        "可调进度会话应在进度条上绘制交互圆点手柄"
    );

    // 1a) 快速 2 帧拖拽：第 1 帧在 30% (01:00) 按下立即预览，第 2 帧移动到 80% (02:40) 并松手，绝不丢 Seek
    let fast_start = egui::pos2(rail.left() + rail.width() * 0.30, rail.center().y);
    let fast_end = egui::pos2(rail.left() + rail.width() * 0.80, rail.center().y);
    let (press_frame, press_out) = render(
        &mut panel,
        &seekable,
        pointer_button(fast_start, true),
        Some(fast_start),
        true,
        true,
    );
    assert!(
        transport(press_out).is_empty(),
        "按下当帧仅预览，松手时再提交 Seek"
    );
    assert!(
        visible_text(&press_frame).iter().any(|(t, _)| t == "01:00"),
        "按下当帧应立即吸附并预览 01:00"
    );
    let (_, fast_release_out) = render(
        &mut panel,
        &seekable,
        pointer_button(fast_end, false),
        Some(fast_end),
        false,
        false,
    );
    let fast_controls = transport(fast_release_out);
    let &[MediaTransport::Seek(fast_secs)] = fast_controls.as_slice() else {
        panic!("两帧快拖松手必须提交一次 Seek，实得: {fast_controls:?}");
    };
    assert!(
        (fast_secs - 160.0).abs() < 1.0,
        "快拖目标应落在 160s 附近，实得: {fast_secs}"
    );

    // 1b) 单击进度条 50% (01:40)
    let click_pt = egui::pos2(rail.left() + rail.width() * 0.50, rail.center().y);
    let (_, click_down_out) = render(
        &mut panel,
        &seekable,
        pointer_button(click_pt, true),
        Some(click_pt),
        true,
        true,
    );
    assert!(transport(click_down_out).is_empty());
    let (_, click_up_out) = render(
        &mut panel,
        &seekable,
        pointer_button(click_pt, false),
        Some(click_pt),
        false,
        false,
    );
    let click_controls = transport(click_up_out);
    let &[MediaTransport::Seek(click_secs)] = click_controls.as_slice() else {
        panic!("单击进度条应提交一次 Seek，实得: {click_controls:?}");
    };
    assert!(
        (click_secs - 100.0).abs() < 1.0,
        "单击 50% 应跳到 100s 附近，实得: {click_secs}"
    );

    // 1c) 在时间码区域横向拖曳不得触发卡片滑动切歌（Next/Prev）或音量调整
    let ts_start = egui::pos2(elapsed_rect.center().x, elapsed_rect.center().y);
    let ts_mid = egui::pos2(ts_start.x + 48.0, ts_start.y);
    let ts_end = egui::pos2(ts_start.x + 84.0, ts_start.y);
    let mut ts_cmds = Vec::new();
    let (_, o1) = render(
        &mut panel,
        &seekable,
        pointer_button(ts_start, true),
        Some(ts_start),
        true,
        true,
    );
    ts_cmds.extend(transport(o1));
    let (_, o2) = render(
        &mut panel,
        &seekable,
        vec![egui::Event::PointerMoved(ts_mid)],
        Some(ts_mid),
        false,
        true,
    );
    ts_cmds.extend(transport(o2));
    let (_, o3) = render(
        &mut panel,
        &seekable,
        pointer_button(ts_end, false),
        Some(ts_end),
        false,
        false,
    );
    ts_cmds.extend(transport(o3));
    assert!(
        ts_cmds.is_empty(),
        "点击或拖动时间码条绝不应触发切歌或调音量手势，实得: {ts_cmds:?}"
    );

    // 2. can_seek == false（例如原版网易云）：只读进度条无圆点、点击/拖动零指令、悬停时在时间码中缝展示「暂不支持外部调进度」且零重叠零越界
    let readonly = MediaSnapshot {
        title: "山海有归期".into(),
        artist: "网易歌手".into(),
        source: "cloudmusic.exe".into(),
        playing: true,
        playback_state: MediaPlaybackState::Playing,
        position_secs: 126.0,
        duration_secs: 174.0,
        has_timeline: true,
        can_seek: false,
        volume: Some((64, false)),
        ..Default::default()
    };
    render(
        &mut panel,
        &readonly,
        vec![egui::Event::PointerGone],
        None,
        false,
        false,
    );
    for _ in 0..2 {
        render(&mut panel, &readonly, vec![], None, false, false);
    }
    let (ro_idle_frame, _) = render(&mut panel, &readonly, vec![], None, false, false);
    let ro_idle_texts = visible_text(&ro_idle_frame);
    let ro_elapsed = ro_idle_texts
        .iter()
        .find(|(t, _)| t == "02:06")
        .expect("只读模式应显示 02:06")
        .1;
    let ro_remain = ro_idle_texts
        .iter()
        .find(|(t, _)| t == "-00:48")
        .expect("只读模式应显示 -00:48")
        .1;
    assert!(
        !ro_idle_texts
            .iter()
            .any(|(t, _)| t.contains("暂不支持外部调进度")),
        "未悬停时不应显示只读提示文案"
    );
    let ro_rail = ro_idle_frame
        .shapes
        .iter()
        .find_map(|clipped| match &clipped.shape {
            egui::Shape::Rect(shape)
                if shape.fill == rail_color
                    && shape.rect.width() > 150.0
                    && shape.rect.center().y < ro_elapsed.center().y =>
            {
                Some(shape.rect)
            }
            _ => None,
        })
        .expect("只读模式应绘制进度底轨");
    let mut ro_circles = Vec::new();
    for clipped in &ro_idle_frame.shapes {
        collect_circles_rec(&clipped.shape, &mut ro_circles);
    }
    assert!(
        !ro_circles.iter().any(|&(c, r)| {
            (c.y - ro_rail.center().y).abs() < 4.0
                && c.x >= ro_rail.left() - 6.0
                && c.x <= ro_rail.right() + 6.0
                && r <= 6.0
        }),
        "不可调进度的只读进度条不应绘制圆点拖动手柄"
    );

    // 悬停只读进度条：不切手型/抓取光标，并在左右时间码之间居中渲染「暂不支持外部调进度」
    let hover_pt = ro_rail.center();
    let (ro_hover_frame, ro_hover_out) = render(
        &mut panel,
        &readonly,
        vec![egui::Event::PointerMoved(hover_pt)],
        Some(hover_pt),
        false,
        false,
    );
    assert_ne!(
        ro_hover_frame.platform_output.cursor_icon,
        egui::CursorIcon::PointingHand,
        "只读进度条悬停不得显示手型光标"
    );
    assert_ne!(
        ro_hover_frame.platform_output.cursor_icon,
        egui::CursorIcon::Grabbing,
        "只读进度条悬停不得显示抓取光标"
    );
    let ro_hover_texts = visible_text(&ro_hover_frame);
    let hint_rect = ro_hover_texts
        .iter()
        .find(|(t, _)| t == "暂不支持外部调进度")
        .unwrap_or_else(|| {
            panic!(
                "只读进度条悬停应在画布中展示「暂不支持外部调进度」，实得: {ro_hover_texts:?}"
            )
        })
        .1;
    let card_panel = ro_hover_out
        .interactive_rects
        .iter()
        .copied()
        .max_by(|a, b| a.height().total_cmp(&b.height()))
        .expect("音乐面板交互区");
    assert!(
        card_panel.contains_rect(hint_rect),
        "提示文案不得越出面板: {hint_rect:?} vs {card_panel:?}"
    );
    assert!(
        hint_rect.left() > ro_elapsed.right() + 1.0 && hint_rect.right() < ro_remain.left() - 1.0,
        "提示文案应严格位于左右时间码之间零重叠: elapsed={ro_elapsed:?}, hint={hint_rect:?}, remain={ro_remain:?}"
    );

    // 在只读进度条上点击并横向拖曳：零 Seek、零切歌、零调音量
    let ro_drag_start = egui::pos2(ro_rail.left() + ro_rail.width() * 0.25, ro_rail.center().y);
    let ro_drag_mid = egui::pos2(ro_rail.left() + ro_rail.width() * 0.55, ro_rail.center().y);
    let ro_drag_end = egui::pos2(ro_rail.left() + ro_rail.width() * 0.85, ro_rail.center().y);
    let mut ro_cmds = Vec::new();
    let (_, ro1) = render(
        &mut panel,
        &readonly,
        pointer_button(ro_drag_start, true),
        Some(ro_drag_start),
        true,
        true,
    );
    ro_cmds.extend(transport(ro1));
    let (_, ro2) = render(
        &mut panel,
        &readonly,
        vec![egui::Event::PointerMoved(ro_drag_mid)],
        Some(ro_drag_mid),
        false,
        true,
    );
    ro_cmds.extend(transport(ro2));
    let (_, ro3) = render(
        &mut panel,
        &readonly,
        pointer_button(ro_drag_end, false),
        Some(ro_drag_end),
        false,
        false,
    );
    ro_cmds.extend(transport(ro3));
    assert!(
        ro_cmds.is_empty(),
        "只读进度条点击/拖动绝不应发出 Seek 或切歌指令，实得: {ro_cmds:?}"
    );
}
