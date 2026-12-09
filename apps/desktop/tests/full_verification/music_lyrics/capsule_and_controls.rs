//! 顶栏胶囊悬停展开、零悬浮提示、单行歌词与超长歌词定时分段测试。
#[allow(unused_imports)]
use crate::common::*;

#[test]
fn top_capsule_hover_expand_no_tooltips_single_line_lyrics_and_compact_tabs() {
    use chrono::TimeZone;
    use pawkit::assist::lyrics::{LyricLine, LyricsDoc, LyricsSnapshot, SyncState};
    use pawkit::assist::safe_clipboard::SafeClipboardService;
    use pawkit::care::{Pomodoro, WeatherPairSnapshot};
    use pawkit::config::{DailyState, PawAnchorMode, PawTab, Settings};
    use pawkit::shell::env_sense::{MediaPlaybackState, MediaSnapshot};
    use pawkit::shell::native_stage::{resolve_top_fixed_placement, resolve_top_paw_canvas, MonitorWorkArea};
    use pawkit::ui::paw_panel::{PawPanelState, TopFixedPawInput};
    use pawkit::ui::theme::install_fonts_and_theme;

    fn collect_texts_rec(shape: &egui::epaint::Shape, out: &mut Vec<String>) {
        match shape {
            egui::epaint::Shape::Text(ts) => out.push(ts.galley.text().to_string()),
            egui::epaint::Shape::Vec(v) => {
                for s in v {
                    collect_texts_rec(s, out);
                }
            }
            _ => {}
        }
    }

    let now = chrono::Local
        .with_ymd_and_hms(2026, 11, 19, 10, 20, 0)
        .single()
        .unwrap();
    let monitors = vec![MonitorWorkArea {
        index: 0,
        work_area: (0, 0, 1920, 1040),
        scale_factor_x100: 100,
        primary: true,
    }];
    let mut settings = Settings {
        stage_scale: 1.0,
        paw_anchor_mode: PawAnchorMode::TopFixed,
        paw_enabled_tabs: PawTab::ALL.to_vec(),
        paw_default_tab: PawTab::Music,
        ..Settings::default()
    };
    settings.food.opened_date = "2026-11-18".into();
    let mut daily = DailyState::default();
    let weather = WeatherPairSnapshot::default();
    let clip_svc = SafeClipboardService::start(false, || {});

    let ctx = egui::Context::default();
    install_fonts_and_theme(&ctx);

    let mut panel = PawPanelState::default();
    panel.top_capsule_morph_t = Some(1.0);

    // 1. 悬停顶栏胶囊超过 0.11s 自动展开面板，且全程零字幕提示（无「单击展开面板」「右键菜单」）
    let place = resolve_top_paw_canvas(settings.paw_top_x, settings.paw_top_monitor, &monitors);
    let mut last_texts = Vec::new();
    let mut hit_heights = Vec::new();
    for step in 0..28 {
        let hover_pt = egui::pos2(place.paw_center_x_in_win, place.paw_center_y_in_win);
        let mut hit_height = 0.0_f32;
        let full = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(place.win_w_pt, place.win_h_pt),
                )),
                time: Some(step as f64 * 0.025),
                events: vec![egui::Event::PointerMoved(hover_pt)],
                ..Default::default()
            },
            |ctx| {
                let out = panel.render_top_fixed(
                    ctx,
                    TopFixedPawInput {
                        now,
                        settings: &settings,
                        daily: &mut daily,
                        pomo: Pomodoro::Idle,
                        sedentary_secs: 900.0,
                        weather: &weather,
                        clip_svc: &clip_svc,
                        recent_otps: &[],
                        media: None,
                        lyrics: None,
                        calendar: None,
                        unreads: &[],
                        active_bubble_kind: None,
                        gesture_owns_click: false,
                        is_top_fixed_mode: true,
                        top_presents: true,
                        placement: place,
                        cursor_in_window: Some(hover_pt),
                        pointer_pressed: false,
                        pointer_down: false,
                        dt_anim: 0.025,
                        life_time: step as f32 * 0.025,
                    },
                );
                hit_height = out.interactive_rects.iter().map(|r| r.height()).fold(0.0, f32::max);
                let blank = egui::pos2(hover_pt.x, place.win_h_pt - 3.0);
                assert!(out.interactive_rects.iter().all(|rect| !rect.contains(blank)));
            },
        );
        hit_heights.push(hit_height);
        last_texts.clear();
        for cs in &full.shapes {
            collect_texts_rec(&cs.shape, &mut last_texts);
        }
        assert!(
            !last_texts.iter().any(|t| t.contains("单击展开面板") || t.contains("右键菜单")),
            "悬停顶栏胶囊绝不渲染白色浮动字幕提示: {last_texts:?}"
        );
    }
    assert!(
        panel.open && panel.opened_by_hover,
        "鼠标放在顶栏胶囊上超过 110ms 后应自动展开面板"
    );

    // 2. 鼠标移出面板区域超过 0.22s 后自动收起回胶囊
    let compact_height = hit_heights[3];
    let expanded_height = *hit_heights.last().unwrap();
    assert!(compact_height > 25.0 && expanded_height > compact_height + 28.0);
    assert!(hit_heights.iter().any(|&height| {
        height > compact_height + 8.0 && height < expanded_height - 8.0
    }), "the panel becomes clickable as its visible outline grows");
    for step in 28..52 {
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(place.win_w_pt, place.win_h_pt),
                )),
                time: Some(step as f64 * 0.025),
                ..Default::default()
            },
            |ctx| {
                let _ = panel.render_top_fixed(
                    ctx,
                    TopFixedPawInput {
                        now,
                        settings: &settings,
                        daily: &mut daily,
                        pomo: Pomodoro::Idle,
                        sedentary_secs: 900.0,
                        weather: &weather,
                        clip_svc: &clip_svc,
                        recent_otps: &[],
                        media: None,
                        lyrics: None,
                        calendar: None,
                        unreads: &[],
                        active_bubble_kind: None,
                        gesture_owns_click: false,
                        is_top_fixed_mode: true,
                        top_presents: true,
                        placement: place,
                        cursor_in_window: None,
                        pointer_pressed: false,
                        pointer_down: false,
                        dt_anim: 0.025,
                        life_time: step as f32 * 0.025,
                    },
                );
            },
        );
    }
    assert!(!panel.open, "鼠标离开自动展开的面板后应平滑收起");

    // 3. 音乐页仅展示单行当前高亮歌词（不渲染上一句/下一句/全文歌词按钮），且各分页紧凑不臃肿
    let media = MediaSnapshot {
        title: "冻结".into(),
        artist: "林俊杰".into(),
        source: "cloudmusic.exe".into(),
        song_id: Some(108914),
        playing: true,
        playback_state: MediaPlaybackState::Playing,
        position_secs: 38.0,
        duration_secs: 288.0,
        has_timeline: true,
        volume: Some((96, false)),
        ..Default::default()
    };
    let synced_lrc = LyricsSnapshot {
        track_key: media.track_key(),
        title: media.title.clone(),
        artist: media.artist.clone(),
        sync_state: SyncState::Synced,
        doc: Some(LyricsDoc {
            synced: true,
            instrumental: false,
            source_label: "网易云".into(),
            lines: vec![
                LyricLine {
                    time_secs: 32.0,
                    text: "你说话不爱说第二遍".into(),
                    translation: None,
                },
                LyricLine {
                    time_secs: 37.0,
                    text: "但偏在情人节那一夜".into(),
                    translation: None,
                },
                LyricLine {
                    time_secs: 43.0,
                    text: "给我你心爱的项链".into(),
                    translation: None,
                },
            ],
            ..Default::default()
        }),
        ..Default::default()
    };

    panel.open_with_tab(Some(PawTab::Music), PawTab::Music);
    panel.panel_t = 1.0;
    let mut music_texts = Vec::new();
    let mut music_rect = egui::Rect::NOTHING;
    let mut volume_control_visible = false;
    for step in 54..58 {
        let vp = panel.desired_floating_viewport_pt(true, 1.0);
        let p_sz = panel.desired_panel_size_pt(settings.stage_scale);
        let place = resolve_top_fixed_placement(
            settings.paw_top_x,
            settings.paw_top_monitor,
            &monitors,
            vp.x,
            vp.y,
            panel.open,
            p_sz.x,
            p_sz.y,
            Some(1.0),
        );
        let full = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(place.win_w_pt, place.win_h_pt),
                )),
                time: Some(step as f64 * 0.025),
                ..Default::default()
            },
            |ctx| {
                let fout = panel.render_top_fixed(
                    ctx,
                    TopFixedPawInput {
                        now,
                        settings: &settings,
                        daily: &mut daily,
                        pomo: Pomodoro::Idle,
                        sedentary_secs: 900.0,
                        weather: &weather,
                        clip_svc: &clip_svc,
                        recent_otps: &[],
                        media: Some(&media),
                        lyrics: Some(&synced_lrc),
                        calendar: None,
                        unreads: &[],
                        active_bubble_kind: None,
                        gesture_owns_click: false,
                        is_top_fixed_mode: true,
                        top_presents: true,
                        placement: place,
                        cursor_in_window: None,
                        pointer_pressed: false,
                        pointer_down: false,
                        dt_anim: 0.025,
                        life_time: step as f32 * 0.025,
                    },
                );
                music_rect = fout
                    .interactive_rects
                    .into_iter()
                    .max_by(|a, b| (a.width() * a.height()).total_cmp(&(b.width() * b.height())))
                    .unwrap_or(egui::Rect::NOTHING);
            },
        );
        music_texts.clear();
        volume_control_visible = full.shapes.iter().any(|shape| {
            matches!(&shape.shape, egui::Shape::Text(text)
                if text.galley.text().contains("96%")
                    && shape.clip_rect.expand(0.8).contains_rect(text.visual_bounding_rect()))
        });
        for cs in &full.shapes {
            collect_texts_rec(&cs.shape, &mut music_texts);
        }
    }
    assert!(volume_control_visible, "音乐页底部的音量控件应完整可见，面板 {music_rect:?}，已渲染文字 {music_texts:?}");
    assert!(
        music_texts.iter().any(|t| t.contains("但偏在情人节那一夜")),
        "音乐页应展示当前正在唱的那一行歌词: {music_texts:?}"
    );
    assert!(
        !music_texts.iter().any(|t| t.contains("你说话不爱说第二遍"))
            && !music_texts.iter().any(|t| t.contains("给我你心爱的项链"))
            && !music_texts.iter().any(|t| t.contains("展开歌词") || t.contains("全文歌词"))
            && !music_texts.iter().any(|t| t == "×"),
        "音乐页歌词优化后应仅展示单行，不渲染上下句、展开全文按钮与右上角 × 关闭钮: {music_texts:?}"
    );
    assert!(
        music_rect.is_positive() && music_rect.height() <= 226.0 && music_rect.width() <= 452.0,
        "音乐页整体尺寸应契合 419pt 灵动岛黄金比例: {music_rect:?}"
    );

    // 4. 校验其他核心页面高度均已大幅精简去臃肿
    let mut t_sec = 2.0_f64;
    for tab in [PawTab::Todo, PawTab::Water, PawTab::Focus, PawTab::Sedentary] {
        panel.open_with_tab(Some(tab), PawTab::Music);
        panel.panel_t = 1.0;
        let mut r = egui::Rect::NOTHING;
        for _ in 0..4 {
            t_sec += 0.025;
            let vp = panel.desired_floating_viewport_pt(true, 1.0);
            let p_sz = panel.desired_panel_size_pt(settings.stage_scale);
            let place = resolve_top_fixed_placement(
                settings.paw_top_x,
                settings.paw_top_monitor,
                &monitors,
                vp.x,
                vp.y,
                panel.open,
                p_sz.x,
                p_sz.y,
                Some(1.0),
            );
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(place.win_w_pt, place.win_h_pt),
                    )),
                    time: Some(t_sec),
                    ..Default::default()
                },
                |ctx| {
                    let fout = panel.render_top_fixed(
                        ctx,
                        TopFixedPawInput {
                            now,
                            settings: &settings,
                            daily: &mut daily,
                            pomo: Pomodoro::Idle,
                            sedentary_secs: 900.0,
                            weather: &weather,
                            clip_svc: &clip_svc,
                            recent_otps: &[],
                            media: None,
                            lyrics: None,
                            calendar: None,
                            unreads: &[],
                            active_bubble_kind: None,
                            gesture_owns_click: false,
                            is_top_fixed_mode: true,
                            top_presents: true,
                            placement: place,
                            cursor_in_window: None,
                            pointer_pressed: false,
                            pointer_down: false,
                            dt_anim: 0.025,
                            life_time: t_sec as f32,
                        },
                    );
                    r = fout
                        .interactive_rects
                        .into_iter()
                        .max_by(|a, b| (a.width() * a.height()).total_cmp(&(b.width() * b.height())))
                        .unwrap_or(egui::Rect::NOTHING);
                },
            );
        }
        assert!(
            r.is_positive() && r.height() <= 184.0 && r.width() <= 452.0,
            "{tab:?} 页面尺寸应契合 419pt 灵动岛紧凑比例: {r:?}"
        );
    }

    // 5. 校验展开态面板严格仅支持按住左上角百宝袋球拖拽脱离顶栏（顶栏空白区不得误触拖动），且右键可呼出「回到进宝身边」
    use pawkit::shell::paw_physics::{GestureOutcome, PawGestureState, PawPressKind};
    use std::time::Instant;

    panel.open_with_tab(Some(PawTab::Water), PawTab::Music);
    panel.panel_t = 1.0;
    t_sec += 0.05;
    let vp = panel.desired_floating_viewport_pt(true, 1.0);
    let p_sz = panel.desired_panel_size_pt(settings.stage_scale);
    let place = resolve_top_fixed_placement(
        settings.paw_top_x,
        settings.paw_top_monitor,
        &monitors,
        vp.x,
        vp.y,
        panel.open,
        p_sz.x,
        p_sz.y,
        Some(1.0),
    );
    // 先跑一帧让面板布局稳定获取顶栏位置
    let mut open_rect = egui::Rect::NOTHING;
    let _ = ctx.run(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(place.win_w_pt, place.win_h_pt),
            )),
            time: Some(t_sec),
            ..Default::default()
        },
        |ctx| {
            let fout = panel.render_top_fixed(
                ctx,
                TopFixedPawInput {
                    now,
                    settings: &settings,
                    daily: &mut daily,
                    pomo: Pomodoro::Idle,
                    sedentary_secs: 900.0,
                    weather: &weather,
                    clip_svc: &clip_svc,
                    recent_otps: &[],
                    media: None,
                    lyrics: None,
                    calendar: None,
                    unreads: &[],
                    active_bubble_kind: None,
                    gesture_owns_click: false,
                    is_top_fixed_mode: true,
                    top_presents: true,
                    placement: place,
                    cursor_in_window: None,
                    pointer_pressed: false,
                    pointer_down: false,
                    dt_anim: 0.025,
                    life_time: t_sec as f32,
                },
            );
            open_rect = fout
                .interactive_rects
                .into_iter()
                .max_by(|a, b| (a.width() * a.height()).total_cmp(&(b.width() * b.height())))
                .unwrap_or(egui::Rect::NOTHING);
        },
    );
    assert!(open_rect.is_positive());

    // 按压展开态顶栏空白居中区不得触发拖动锚点
    let blank_hdr_pt = egui::pos2(open_rect.center().x, open_rect.min.y + 3.0);
    t_sec += 0.025;
    let mut blank_pressed_center = None;
    let _ = ctx.run(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(place.win_w_pt, place.win_h_pt),
            )),
            time: Some(t_sec),
            events: vec![
                egui::Event::PointerMoved(blank_hdr_pt),
                egui::Event::PointerButton {
                    pos: blank_hdr_pt,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            ..Default::default()
        },
        |ctx| {
            let fout = panel.render_top_fixed(
                ctx,
                TopFixedPawInput {
                    now,
                    settings: &settings,
                    daily: &mut daily,
                    pomo: Pomodoro::Idle,
                    sedentary_secs: 900.0,
                    weather: &weather,
                    clip_svc: &clip_svc,
                    recent_otps: &[],
                    media: None,
                    lyrics: None,
                    calendar: None,
                    unreads: &[],
                    active_bubble_kind: None,
                    gesture_owns_click: false,
                    is_top_fixed_mode: true,
                    top_presents: true,
                    placement: place,
                    cursor_in_window: Some(blank_hdr_pt),
                    pointer_pressed: true,
                    pointer_down: true,
                    dt_anim: 0.025,
                    life_time: t_sec as f32,
                },
            );
            blank_pressed_center = fout.paw_pressed_center_win;
        },
    );
    assert!(
        blank_pressed_center.is_none(),
        "展开面板顶栏空白居中区按下左键不得触发百宝袋拖拽锚点"
    );
    t_sec += 0.025;
    let _ = ctx.run(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(place.win_w_pt, place.win_h_pt),
            )),
            time: Some(t_sec),
            events: vec![
                egui::Event::PointerMoved(blank_hdr_pt),
                egui::Event::PointerButton {
                    pos: blank_hdr_pt,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            ..Default::default()
        },
        |ctx| {
            let _ = panel.render_top_fixed(
                ctx,
                TopFixedPawInput {
                    now,
                    settings: &settings,
                    daily: &mut daily,
                    pomo: Pomodoro::Idle,
                    sedentary_secs: 900.0,
                    weather: &weather,
                    clip_svc: &clip_svc,
                    recent_otps: &[],
                    media: None,
                    lyrics: None,
                    calendar: None,
                    unreads: &[],
                    active_bubble_kind: None,
                    gesture_owns_click: false,
                    is_top_fixed_mode: true,
                    top_presents: true,
                    placement: place,
                    cursor_in_window: Some(blank_hdr_pt),
                    pointer_pressed: false,
                    pointer_down: false,
                    dt_anim: 0.025,
                    life_time: t_sec as f32,
                },
            );
        },
    );

    // 严格从左上角百宝袋球按压起手拖拽
    let grab_pt = egui::pos2(open_rect.left() + 24.0, open_rect.top() + 19.0);
    t_sec += 0.025;
    let mut pressed_center = None;
    let _ = ctx.run(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(place.win_w_pt, place.win_h_pt),
            )),
            time: Some(t_sec),
            events: vec![
                egui::Event::PointerMoved(grab_pt),
                egui::Event::PointerButton {
                    pos: grab_pt,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            ..Default::default()
        },
        |ctx| {
            let fout = panel.render_top_fixed(
                ctx,
                TopFixedPawInput {
                    now,
                    settings: &settings,
                    daily: &mut daily,
                    pomo: Pomodoro::Idle,
                    sedentary_secs: 900.0,
                    weather: &weather,
                    clip_svc: &clip_svc,
                    recent_otps: &[],
                    media: None,
                    lyrics: None,
                    calendar: None,
                    unreads: &[],
                    active_bubble_kind: None,
                    gesture_owns_click: false,
                    is_top_fixed_mode: true,
                    top_presents: true,
                    placement: place,
                    cursor_in_window: Some(grab_pt),
                    pointer_pressed: true,
                    pointer_down: true,
                    dt_anim: 0.025,
                    life_time: t_sec as f32,
                },
            );
            pressed_center = fout.paw_pressed_center_win;
            assert_eq!(fout.paw_pressed_kind, Some(PawPressKind::Primary));
        },
    );
    let c_win = pressed_center.expect("展开面板左上角百宝袋球按下左键应触发百宝袋拖拽锚点");
    let mut gesture = PawGestureState::default();
    let t0 = Instant::now();
    let paw_px = (
        place.win_x_px + c_win.x.round() as i32,
        place.win_y_px + c_win.y.round() as i32,
    );
    let press_px = (
        place.win_x_px + grab_pt.x.round() as i32,
        place.win_y_px + grab_pt.y.round() as i32,
    );
    let _ = gesture.begin_press_button(
        press_px,
        paw_px,
        PawAnchorMode::TopFixed,
        monitors[0],
        PawPressKind::Primary,
        t0,
    );
    // 向下拖动 90px 超过脱离顶边阈值：立即进入 EnteredDrag 收起面板并平滑变形为自由百宝球
    let o1 = gesture.tick_buttons(
        t0 + std::time::Duration::from_millis(32),
        0.032,
        Some((press_px.0, press_px.1 + 90)),
        true,
        false,
        false,
        &monitors,
        None,
        false,
    );
    assert_eq!(o1, GestureOutcome::EnteredDrag);
    panel.close();
    let _ = gesture.tick_buttons(
        t0 + std::time::Duration::from_millis(64),
        0.032,
        Some((press_px.0, press_px.1 + 120)),
        true,
        false,
        false,
        &monitors,
        None,
        false,
    );
    assert!(
        gesture.top_capsule_morph_t(true) < 0.25,
        "从展开面板顶栏下拉超过阈值后应顺利脱离顶栏恢复圆球形态"
    );

    // 验证展开态下右键点击面板顶栏可正常弹出「回到进宝身边」菜单
    panel.open_with_tab(Some(PawTab::Water), PawTab::Music);
    panel.panel_t = 1.0;
    panel.show_context_menu = true;
    let mut menu_texts = Vec::new();
    for i in 0..2 {
        t_sec += 0.025;
        let ev = if i == 0 {
            vec![egui::Event::PointerButton {
                pos: grab_pt,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }]
        } else {
            Vec::new()
        };
        let full_menu = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(place.win_w_pt, place.win_h_pt),
                )),
                time: Some(t_sec),
                events: ev,
                ..Default::default()
            },
            |ctx| {
                let _ = panel.render_top_fixed(
                    ctx,
                    TopFixedPawInput {
                        now,
                        settings: &settings,
                        daily: &mut daily,
                        pomo: Pomodoro::Idle,
                        sedentary_secs: 900.0,
                        weather: &weather,
                        clip_svc: &clip_svc,
                        recent_otps: &[],
                        media: None,
                        lyrics: None,
                        calendar: None,
                        unreads: &[],
                        active_bubble_kind: None,
                        gesture_owns_click: false,
                        is_top_fixed_mode: true,
                        top_presents: true,
                        placement: place,
                        cursor_in_window: Some(grab_pt),
                        pointer_pressed: false,
                        pointer_down: false,
                        dt_anim: 0.025,
                        life_time: t_sec as f32,
                    },
                );
            },
        );
        menu_texts.clear();
        for cs in &full_menu.shapes {
            collect_texts_rec(&cs.shape, &mut menu_texts);
        }
    }
    assert!(
        menu_texts.iter().any(|t| t.contains("回到进宝身边")),
        "展开面板状态下右键菜单应完整渲染「回到进宝身边」: {menu_texts:?}"
    );
}

#[test]
fn collapsed_music_fits_measured_text_and_times_long_lyric_segments() {
    use chrono::TimeZone;
    use pawkit::assist::lyrics::{LyricLine, LyricsDoc, LyricsSnapshot, SyncState};
    use pawkit::config::{PawAnchorMode, PawMusicBarMode, PawTab};
    use pawkit::shell::env_sense::MediaSnapshot;
    use pawkit::shell::native_stage::{resolve_top_paw_canvas, MonitorWorkArea};
    use pawkit::ui::paw_panel::{PawPanelState, TopFixedPawInput};

    let ctx = egui::Context::default();
    pawkit::ui::theme::install_fonts_and_theme(&ctx);
    let mut panel = PawPanelState::default();
    let now = Local.with_ymd_and_hms(2026, 11, 22, 23, 12, 0).unwrap();
    let mut daily = DailyState::default();
    let clip_svc = SafeClipboardService::start(false, || {});
    let weather = WeatherPairSnapshot::default();
    let placement = resolve_top_paw_canvas(0.96, None, &[MonitorWorkArea {
        index: 0, work_area: (0, 0, 1920, 1040), scale_factor_x100: 150, primary: true,
    }]);
    let bounds = egui::Rect::from_min_size(
        egui::Pos2::ZERO, egui::vec2(placement.win_w_pt, placement.win_h_pt),
    );
    let mut settings = Settings {
        paw_anchor_mode: PawAnchorMode::TopFixed,
        paw_music_bar_mode: PawMusicBarMode::SingleLineLyric,
        paw_default_tab: PawTab::Music,
        paw_reduce_motion: true,
        lyrics_enabled: true,
        ..Default::default()
    };
    let mut media = MediaSnapshot {
        title: "今晚有风".into(),
        artist: "窗边乐团".into(),
        source: "cloudmusic.exe".into(),
        playing: true,
        has_timeline: true,
        duration_secs: 100.0,
        position_secs: 8.0,
        ..Default::default()
    };
    let normal = "把整句唱给窗边的小猫和晚风";
    let long = "开头的这一段会先出现，然后我们沿着窗前的道路慢慢往前走，穿过安静的小巷和明亮的大街，再把这首歌唱给每一个认真听歌的人，直到能看到完整的末尾";
    let snapshot = LyricsSnapshot {
        track_key: media.track_key(),
        sync_state: SyncState::Synced,
        doc: Some(LyricsDoc {
            synced: true,
            instrumental: false,
            source_label: "fixture".into(),
            lines: vec![
                LyricLine { time_secs: 0.0, text: normal.into(), translation: None },
                LyricLine { time_secs: 10.0, text: long.into(), translation: None },
                LyricLine { time_secs: 22.0, text: "第三句".into(), translation: None },
            ],
            ..Default::default()
        }),
        ..Default::default()
    };

    let mut render = |settings: &Settings, media: &MediaSnapshot, lyrics: Option<&LyricsSnapshot>| {
        let mut capsule = egui::Rect::NOTHING;
        let frame = ctx.run(
            egui::RawInput { screen_rect: Some(bounds), ..Default::default() },
            |ctx| {
                let out = panel.render_top_fixed(ctx, TopFixedPawInput {
                    now, settings, daily: &mut daily, pomo: Pomodoro::Idle, sedentary_secs: 0.0,
                    weather: &weather, clip_svc: &clip_svc, recent_otps: &[],
                    media: Some(media), lyrics, calendar: None, unreads: &[],
                    active_bubble_kind: None, gesture_owns_click: false, is_top_fixed_mode: true,
                    top_presents: true, placement, cursor_in_window: None, pointer_pressed: false,
                    pointer_down: false, dt_anim: 0.016, life_time: 1.0,
                });
                capsule = out.interactive_rects.into_iter()
                    .max_by(|a, b| a.width().total_cmp(&b.width())).unwrap();
            },
        );
        let mut visible = Vec::new();
        for shape in frame.shapes {
            let mut texts = Vec::new();
            test_collect_texts_rec(&shape.shape, &mut texts);
            visible.extend(texts.into_iter().filter(|(_, rect)| shape.clip_rect.expand(0.8).contains_rect(*rect)));
        }
        (capsule, visible.into_iter().map(|(text, _)| text).collect::<Vec<_>>())
    };
    render(&settings, &media, Some(&snapshot));
    let (original_bounds, first) = render(&settings, &media, Some(&snapshot));
    assert!(first.iter().any(|text| text == normal), "{first:?}");
    assert!(bounds.contains_rect(original_bounds));

    let mut segments = Vec::new();
    for tick in 0..120 {
        media.position_secs = 10.0 + (f64::from(tick) + 0.5) / 10.0;
        let (segment_bounds, visible) = render(&settings, &media, Some(&snapshot));
        assert_eq!(original_bounds, segment_bounds, "分段时胶囊位置和宽度应稳定");
        let segment = visible.into_iter()
            .find(|text| !text.is_empty() && long.contains(text.as_str()))
            .expect("超长歌词分段应完整显示");
        if segments.last() != Some(&segment) {
            segments.push(segment);
        }
    }
    assert!(segments.len() > 1, "超长歌词应分段");
    assert_eq!(segments.concat(), long, "从开头播到结尾应能读完每一段");

    settings.paw_music_bar_mode = PawMusicBarMode::LyricOrTitle;
    media.title = "新歌已切换".into();
    let (_, switched) = render(&settings, &media, Some(&snapshot));
    assert!(switched.iter().any(|text| text == "新歌已切换"), "{switched:?}");
    assert!(switched.iter().all(|text| !text.ends_with("完整的末尾")));
}
