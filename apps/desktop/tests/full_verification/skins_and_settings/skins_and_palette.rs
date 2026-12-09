//! 桌面皮肤预设、配色体系与全页视觉验收测试。
#[allow(unused_imports)]
use crate::common::*;

#[test]
fn desktop_skin_presets_apply_mocha_night_and_island_sea_end_to_end() {
    use pawkit::config::{DesktopSkinPreset, PawAnchorMode, PawTab};
    use pawkit::shell::native_stage::{resolve_top_fixed_placement, MonitorWorkArea};
    use pawkit::ui::paw_panel::{PawPanelState, TopFixedPawInput};
    use pawkit::ui::theme::{active_desktop_skin, install_fonts_and_theme, wcag_contrast};

    let ctx = egui::Context::default();
    install_fonts_and_theme(&ctx);
    let now = Local.with_ymd_and_hms(2026, 11, 18, 22, 15, 0).unwrap();

    let mut settings = Settings {
        stage_scale: 1.0,
        paw_anchor_mode: PawAnchorMode::TopFixed,
        paw_reduce_motion: true,
        desktop_skin: DesktopSkinPreset::MochaNight,
        ..Settings::default()
    };
    let mut daily = DailyState::default();
    let weather = WeatherPairSnapshot::default();
    let clip_svc = SafeClipboardService::start(false, || {});
    let monitors = vec![MonitorWorkArea {
        index: 0,
        work_area: (0, 0, 1920, 1040),
        scale_factor_x100: 100,
        primary: true,
    }];

    let mut panel = PawPanelState::default();
    panel.open_with_tab(Some(PawTab::Water), PawTab::Music);
    let sz = panel.current_panel_size_pt(1.0);
    let placement = resolve_top_fixed_placement(
        0.5,
        Some(0),
        &monitors,
        196.0,
        46.0,
        true,
        sz.x + 24.0,
        sz.y + 12.0,
        Some(1.0),
    );

    let mut rendered = None;
    for _ in 0..2 {
        rendered = Some(ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(placement.win_w_pt, placement.win_h_pt),
                )),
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
                        sedentary_secs: 0.0,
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
                        placement,
                        cursor_in_window: None,
                        pointer_pressed: false,
                        pointer_down: false,
                        dt_anim: 1.0 / 60.0,
                        life_time: 1.0,
                    },
                );
            },
        ));
    }
    let night_skin = active_desktop_skin(&ctx);
    assert!(night_skin.is_dark, "MochaNight 应同步激活深色皮肤令牌");
    assert!(
        wcag_contrast(night_skin.text_primary, night_skin.surface) >= 7.0,
        "MochaNight 主文字对比度须达到 7.0+"
    );
    let mut texts = Vec::new();
    for cs in &rendered.unwrap().shapes {
        test_collect_texts_rec(&cs.shape, &mut texts);
    }
    assert!(
        texts.iter().any(|(t, _)| t.contains("健康") || t.contains("喝一口") || t.contains("今日饮水") || t.contains("记一杯")),
        "暗夜皮肤下面板应正常渲染分页内容: {texts:?}"
    );

    // 切换液态玻璃皮肤：is_liquid_glass / uses_backdrop_blur / 浅色高对比均生效
    settings.desktop_skin = DesktopSkinPreset::LiquidGlass;
    let _ = ctx.run(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(placement.win_w_pt, placement.win_h_pt),
            )),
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
                    sedentary_secs: 0.0,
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
                    placement,
                    cursor_in_window: None,
                    pointer_pressed: false,
                    pointer_down: false,
                    dt_anim: 1.0 / 60.0,
                    life_time: 1.2,
                },
            );
        },
    );
    let glass_skin = active_desktop_skin(&ctx);
    assert!(
        glass_skin.is_liquid_glass
            && !glass_skin.uses_backdrop_blur
            && !glass_skin.is_dark
            && glass_skin.surface_glass.a() == 115
    );
}

#[test]
fn overhaul_six_skins_music_inline_expanded_and_shelf_dropzone() {
    use chrono::TimeZone;
    use pawkit::assist::lyrics::{LyricLine, LyricsDoc, LyricsSnapshot, SyncState};
    use pawkit::config::{DesktopSkinPreset, PawAnchorMode, PawTab, SettingsTheme};
    use pawkit::shell::env_sense::{MediaPlaybackState, MediaSnapshot};
    use pawkit::shell::native_stage::{resolve_top_paw_canvas, MonitorWorkArea};
    use pawkit::ui::paw_panel::{PawFrameOutput, PawPanelState, TopFixedPawInput};
    use pawkit::ui::settings_window::SETTINGS_DEFAULT_SIZE;
    use pawkit::ui::stage_view::StageCommand;
    use pawkit::ui::theme::{
        active_desktop_skin, install_fonts_and_theme, wcag_contrast, DesktopSkinPalette,
    };

    fn srgb_luminance(c: egui::Color32) -> f64 {
        let ch = |v: u8| {
            let x = v as f64 / 255.0;
            if x <= 0.03928 {
                x / 12.92
            } else {
                ((x + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * ch(c.r()) + 0.7152 * ch(c.g()) + 0.0722 * ch(c.b())
    }

    fn collect_shape_bounds_rec(
        shape: &egui::Shape,
        clip: egui::Rect,
        texts: &mut Vec<(String, egui::Rect, egui::Rect)>,
        solids: &mut Vec<(egui::Rect, egui::Rect)>,
        dash_segments: &mut usize,
    ) {
        match shape {
            egui::Shape::Text(ts) => {
                let r = ts.visual_bounding_rect();
                if !ts.galley.text().is_empty() && r.is_finite() {
                    texts.push((ts.galley.text().to_owned(), r, clip));
                }
            }
            egui::Shape::Rect(rs) => {
                if rs.rect.is_finite() && rs.fill.a() >= 180 {
                    solids.push((rs.rect, clip));
                }
            }
            egui::Shape::Circle(cs) => {
                let r = egui::Rect::from_center_size(
                    cs.center,
                    egui::Vec2::splat(cs.radius * 2.0),
                );
                if r.is_finite() && cs.fill.a() >= 180 {
                    solids.push((r, clip));
                }
            }
            egui::Shape::LineSegment { points: [a, b], stroke } => {
                let len = (*b - *a).length();
                if stroke.width > 0.3 && (1.5..=10.0).contains(&len) {
                    *dash_segments += 1;
                }
            }
            egui::Shape::Path(path) if !path.closed => {
                let len = path
                    .points
                    .windows(2)
                    .map(|w| (w[1] - w[0]).length())
                    .sum::<f32>();
                if path.stroke.width > 0.3 && (1.5..=14.0).contains(&len) {
                    *dash_segments += 1;
                }
            }
            egui::Shape::Vec(children) => {
                for child in children {
                    collect_shape_bounds_rec(child, clip, texts, solids, dash_segments);
                }
            }
            _ => {}
        }
    }

    // 1. 验证 8 套 DesktopSkinPreset（含 ClassicBlack「玄墨纯黑」、FluidCloud「流彩云境」、SakuraMist「绯樱轻雾」与 MochaNight「夜幕暗璃」）WCAG、胶囊抬升与设置搜索
    assert_eq!(DesktopSkinPreset::ALL.len(), 8);
    assert_eq!(DesktopSkinPreset::SakuraMist.label(), "初樱柔粉");
    assert_eq!(DesktopSkinPreset::SakuraMist.id_key(), "sakura_mist");
    assert_eq!(
        serde_json::from_str::<DesktopSkinPreset>(r#""sakura_mist""#).unwrap(),
        DesktopSkinPreset::SakuraMist
    );
    assert_eq!(
        serde_json::from_str::<DesktopSkinPreset>(r#""pitch_violet""#).unwrap(),
        DesktopSkinPreset::ClassicBlack
    );

    let sakura = DesktopSkinPalette::sakura_mist();
    assert!(!sakura.is_dark, "SakuraMist 应为浅色樱花瓷纸皮肤");
    assert_eq!(sakura.surface, egui::Color32::from_rgb(0xFD, 0xF2, 0xF5));
    assert!(
        sakura.caramel.r() > sakura.caramel.b() && sakura.caramel.b() > sakura.caramel.g(),
        "SakuraMist 强调色应为绯樱梅红而非橙色: {:?}",
        sakura.caramel
    );
    assert!(
        sakura.primary_button_fill.r() > sakura.primary_button_fill.b()
            && sakura.primary_button_fill.b() > sakura.primary_button_fill.g(),
        "SakuraMist 主按钮底色应为绯梅玫瑰红: {:?}",
        sakura.primary_button_fill
    );

    let mocha = DesktopSkinPalette::mocha_night();
    assert!(mocha.is_dark, "MochaNight 应为冷调石墨深色皮肤");
    assert!(
        mocha.caramel.b() > mocha.caramel.g() && mocha.caramel.g() > mocha.caramel.r(),
        "MochaNight 强调色必须彻底去橙色、采用晴空蓝: {:?}",
        mocha.caramel
    );
    assert!(
        mocha.primary_button_fill.b() > mocha.primary_button_fill.r(),
        "MochaNight 主按钮必须零橙色: {:?}",
        mocha.primary_button_fill
    );

    let crisp_white = egui::Color32::from_rgb(0xFC, 0xFD, 0xFF);
    for (name, skin) in [("SakuraMist", sakura), ("MochaNight", mocha)] {
        assert!(
            wcag_contrast(skin.text_primary, skin.surface) >= 7.0,
            "{name} text_primary 对比度不足"
        );
        assert!(
            wcag_contrast(skin.text_secondary, skin.surface) >= 4.5,
            "{name} text_secondary 对比度不足"
        );
        assert!(
            wcag_contrast(skin.text_muted, skin.surface) >= 4.5
                && wcag_contrast(skin.text_muted, skin.stage_card) >= 4.5,
            "{name} text_muted 在面板与卡片上均须满足 WCAG >= 4.5"
        );
        assert!(
            wcag_contrast(skin.caramel, skin.surface) >= 4.5
                && wcag_contrast(skin.caramel, skin.selected_pill) >= 4.5,
            "{name} 强调色在面板与悬浮胶囊上均须满足 WCAG >= 4.5"
        );
        assert!(
            wcag_contrast(crisp_white, skin.primary_button_fill) >= 4.5,
            "{name} 主操作按钮白字对比度须满足 WCAG >= 4.5"
        );
        assert!(
            srgb_luminance(skin.selected_pill) > srgb_luminance(skin.segmented_well) + 0.008
                && srgb_luminance(skin.selected_pill) > srgb_luminance(skin.surface) + 0.005
                && skin.selected_pill_border != egui::Color32::TRANSPARENT,
            "{name} selected_pill ({:?}) 应清晰悬浮高于凹槽 segmented_well ({:?}) 与底面 ({:?})",
            skin.selected_pill,
            skin.segmented_well,
            skin.surface
        );
    }

    let ctx = egui::Context::default();
    install_fonts_and_theme(&ctx);
    let now = Local.with_ymd_and_hms(2026, 11, 24, 2, 45, 0).unwrap();
    let weather = WeatherPairSnapshot::default();
    let clip_svc = SafeClipboardService::start(false, || {});
    let mail_snap = MailStatusSnapshot::default();

    let mut ui_book = SettingsBookUi::default();
    ui_book.request_open(Some(4));
    let mut cfg_for_search = Settings {
        desktop_skin: DesktopSkinPreset::SakuraMist,
        settings_theme: SettingsTheme::MochaDark,
        ..Default::default()
    };
    let mut search_daily = DailyState::default();
    ui_book.request_open_section(pawkit::ui::settings_view::SettingsSection::DesktopTheme);
    let mut search_out = egui::FullOutput::default();
    for _ in 0..2 {
        search_out = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(SETTINGS_DEFAULT_SIZE[0], SETTINGS_DEFAULT_SIZE[1]),
                )),
                ..Default::default()
            },
            |ctx| {
                let _ = ui_book.show_if_open(
                    ctx,
                    now,
                    &mut cfg_for_search,
                    &mut search_daily,
                    &weather,
                    &clip_svc,
                    &mail_snap,
                    &[],
                    false,
                    false,
                );
            },
        );
    }
    let mut skin_search_texts = Vec::new();
    for cs in &search_out.shapes {
        test_collect_texts_rec(&cs.shape, &mut skin_search_texts);
    }
    for preset in DesktopSkinPreset::ALL {
        assert!(
            skin_search_texts.iter().any(|(t, _)| t.contains(preset.label())),
            "桌面主题详情应完整展示预设 {:?}",
            preset.label()
        );
    }

    // 2. 所有主题共用音乐布局，歌手与音源同排，展开歌词和播控均完整显示。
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
    let bounds = egui::Rect::from_min_size(
        egui::Pos2::ZERO,
        egui::vec2(placement.win_w_pt, placement.win_h_pt),
    );
    let paused_media = MediaSnapshot {
        title: "山海有归期".into(),
        artist: "高骏生/陆怡雯、吕帅".into(),
        source: "cloudmusic.exe".into(),
        playing: false,
        playback_state: MediaPlaybackState::Paused,
        has_timeline: true,
        position_secs: 129.0,
        duration_secs: 177.0,
        volume: Some((96, false)),
        ..Default::default()
    };
    let rich_lyrics = LyricsSnapshot {
        track_key: paused_media.track_key(),
        title: paused_media.title.clone(),
        artist: paused_media.artist.clone(),
        sync_state: SyncState::Synced,
        show_translation: true,
        doc: Some(LyricsDoc {
            synced: true,
            instrumental: false,
            source_label: "网易云".into(),
            lines: vec![
                LyricLine {
                    time_secs: 120.0,
                    text: "穿过晚风吹拂的长街".into(),
                    translation: None,
                },
                LyricLine {
                    time_secs: 126.0,
                    text: "把漫长旅途里的星光都写成同一首歌唱给你听".into(),
                    translation: Some("Writing every starlight into one song".into()),
                },
                LyricLine {
                    time_secs: 135.0,
                    text: "下一段旋律轻轻响起".into(),
                    translation: None,
                },
            ],
            ..Default::default()
        }),
        ..Default::default()
    };

    let mut shared_panel_sizes = [None, None];
    for preset in DesktopSkinPreset::ALL {
        for (scale_index, scale) in [1.0_f32, 0.65_f32].into_iter().enumerate() {
            let mut panel = PawPanelState::default();
            panel.open_with_tab(Some(PawTab::Music), PawTab::Music);
            panel.lyrics_expanded = true;
            let settings = Settings {
                stage_scale: scale,
                desktop_skin: preset,
                paw_anchor_mode: PawAnchorMode::TopFixed,
                paw_enabled_tabs: PawTab::ALL.to_vec(),
                paw_default_tab: PawTab::Music,
                paw_reduce_motion: true,
                lyrics_enabled: true,
                ..Default::default()
            };
            let mut daily = DailyState::default();
            let mut frame = egui::FullOutput::default();
            let mut out = PawFrameOutput::default();
            for _ in 0..4 {
                frame = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(bounds),
                        ..Default::default()
                    },
                    |ctx| {
                        out = panel.render_top_fixed(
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
                                media: Some(&paused_media),
                                lyrics: Some(&rich_lyrics),
                                calendar: None,
                                unreads: &[],
                                active_bubble_kind: None,
                                gesture_owns_click: false,
                                is_top_fixed_mode: true,
                                top_presents: true,
                                placement,
                                cursor_in_window: None,
                                pointer_pressed: false,
                                pointer_down: false,
                                dt_anim: 1.0 / 60.0,
                                life_time: 1.0,
                            },
                        );
                    },
                );
            }
            let active_skin = active_desktop_skin(&ctx);
            assert_eq!(active_skin.surface, DesktopSkinPalette::resolve(preset, 165, false).surface);

            let panel_bounds = out
                .interactive_rects
                .iter()
                .copied()
                .max_by(|a, b| a.height().total_cmp(&b.height()))
                .expect("展开态音乐页应输出面板边界");

            let panel_size = panel_bounds.size();
            let expected_size = shared_panel_sizes[scale_index].get_or_insert(panel_size);
            assert!(
                (panel_size - *expected_size).length() <= 0.9,
                "更换主题应保持音乐布局尺寸 ({preset:?}, scale={scale}): {panel_size:?} != {expected_size:?}"
            );

            let mut texts = Vec::new();
            let mut solids = Vec::new();
            let mut dashes = 0usize;
            for cs in &frame.shapes {
                collect_shape_bounds_rec(&cs.shape, cs.clip_rect, &mut texts, &mut solids, &mut dashes);
            }

            assert!(
                !texts
                    .iter()
                    .any(|(t, _, _)| t.contains("已暂停") || t.contains("播放中")),
                "音乐页严禁渲染「已暂停」或「播放中」徽标 ({preset:?}, scale={scale})"
            );

            assert!(
                texts.iter().any(|(t, _, _)| t == "高骏生 / 陆怡雯 / 吕帅 · 网易云音乐"),
                "音乐来源应与歌手合并为一行 ({preset:?}, scale={scale})"
            );
            assert!(
                !texts.iter().any(|(t, _, _)| t.contains("时间偏移")),
                "展开歌词只展示歌词内容 ({preset:?}, scale={scale})"
            );

            for must in [
                "穿过晚风吹拂的长街",
                "把漫长旅途里的星光都写成同一首歌",
                "下一段旋律轻轻响起",
                "02:09",
                "-00:48",
                "歌词",
                "96%",
            ] {
                assert!(
                    texts.iter().any(|(t, _, _)| t.contains(must)),
                    "展开歌词态应完整渲染「{must}」({preset:?}, scale={scale})"
                );
            }

            // 校验面板内 100% 文字与实体控件图元完全落在自适应面板与裁剪框内，零底部截断
            for (txt, rect, clip) in &texts {
                if rect.top() >= panel_bounds.top() - 1.0 {
                    assert!(
                        clip.expand(0.9).contains_rect(*rect)
                            && panel_bounds.expand(0.9).contains_rect(*rect),
                        "展开歌词态文字「{txt}」发生裁切或越界 ({preset:?}, scale={scale}): rect={rect:?}, clip={clip:?}, panel={panel_bounds:?}"
                    );
                }
            }
            for (rect, clip) in &solids {
                if panel_bounds.contains(rect.center()) && rect.width() < panel_bounds.width() - 2.0 {
                    assert!(
                        rect.bottom() <= panel_bounds.bottom() + 0.9
                            && clip.expand(1.0).contains_rect(*rect),
                        "展开歌词态控件图元底部被截断 ({preset:?}, scale={scale}): rect={rect:?}, clip={clip:?}, panel={panel_bounds:?}"
                    );
                }
            }
            assert!(
                !solids.iter().any(|(rect, _)| {
                    rect.width() <= 14.0
                        && rect.height() >= 28.0
                        && rect.left() > panel_bounds.right() - 18.0
                        && panel_bounds.contains_rect(*rect)
                }),
                "展开歌词态自适应高度应精确容纳全部内容，不应出现右侧滚动条 ({preset:?}, scale={scale})"
            );
        }
    }

    // 3. 验证 PawTab::Shelf 空态渲染极简虚线投递区「把文件拖到这儿」，点击触发 StageCommand::PickShelfFiles
    let mut shelf_panel = PawPanelState::default();
    shelf_panel.open_with_tab(Some(PawTab::Shelf), PawTab::Shelf);
    let shelf_settings = Settings {
        desktop_skin: DesktopSkinPreset::SakuraMist,
        paw_anchor_mode: PawAnchorMode::TopFixed,
        paw_enabled_tabs: PawTab::ALL.to_vec(),
        paw_default_tab: PawTab::Shelf,
        paw_reduce_motion: true,
        ..Default::default()
    };
    let mut shelf_daily = DailyState::default();
    assert!(shelf_daily.shelf_files.is_empty());

    let mut shelf_frame = egui::FullOutput::default();
    let mut shelf_out = PawFrameOutput::default();
    for _ in 0..3 {
        shelf_frame = ctx.run(
            egui::RawInput {
                screen_rect: Some(bounds),
                ..Default::default()
            },
            |ctx| {
                shelf_out = shelf_panel.render_top_fixed(
                    ctx,
                    TopFixedPawInput {
                        now,
                        settings: &shelf_settings,
                        daily: &mut shelf_daily,
                        pomo: Pomodoro::Idle,
                        sedentary_secs: 0.0,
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
                        placement,
                        cursor_in_window: None,
                        pointer_pressed: false,
                        pointer_down: false,
                        dt_anim: 1.0 / 60.0,
                        life_time: 1.0,
                    },
                );
            },
        );
    }
    let shelf_bounds = shelf_out
        .interactive_rects
        .iter()
        .copied()
        .max_by(|a, b| a.height().total_cmp(&b.height()))
        .expect("暂存页应输出面板边界");
    let mut shelf_texts = Vec::new();
    let mut shelf_solids = Vec::new();
    let mut shelf_dashes = 0usize;
    for cs in &shelf_frame.shapes {
        collect_shape_bounds_rec(
            &cs.shape,
            cs.clip_rect,
            &mut shelf_texts,
            &mut shelf_solids,
            &mut shelf_dashes,
        );
    }
    let drop_title_rect = shelf_texts
        .iter()
        .find(|(t, _, _)| t == "把文件拖到这儿")
        .map(|(_, r, _)| *r)
        .expect("空暂存页应渲染「把文件拖到这儿」主标题");
    assert!(
        shelf_bounds.contains_rect(drop_title_rect),
        "「把文件拖到这儿」应完整位于暂存面板内部"
    );
    assert!(
        shelf_texts
            .iter()
            .any(|(t, _, _)| t.contains("只记位置，不复制文件")),
        "空暂存页应渲染副标题说明"
    );
    assert!(
        shelf_dashes >= 24,
        "空暂存页应绘制圆角虚线投递框外框线段，实测段数={shelf_dashes}"
    );

    let click_pt = drop_title_rect.center();
    let mut shelf_cmds = Vec::new();
    for pressed in [true, false] {
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(bounds),
                events: vec![
                    egui::Event::PointerMoved(click_pt),
                    egui::Event::PointerButton {
                        pos: click_pt,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                ..Default::default()
            },
            |ctx| {
                let click_out = shelf_panel.render_top_fixed(
                    ctx,
                    TopFixedPawInput {
                        now,
                        settings: &shelf_settings,
                        daily: &mut shelf_daily,
                        pomo: Pomodoro::Idle,
                        sedentary_secs: 0.0,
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
                        placement,
                        cursor_in_window: Some(click_pt),
                        pointer_pressed: pressed,
                        pointer_down: pressed,
                        dt_anim: 1.0 / 60.0,
                        life_time: 1.05,
                    },
                );
                shelf_cmds.extend(click_out.commands);
            },
        );
    }
    assert!(
        shelf_cmds
            .iter()
            .any(|cmd| matches!(cmd, StageCommand::PickShelfFiles)),
        "点击空暂存虚线投递区应发出 StageCommand::PickShelfFiles，实得 {shelf_cmds:?}"
    );

    // 全量百宝袋源码严禁出现任何悬浮提示弹窗（截断文件名通过顶栏内联展示，防止透明视口裁切）
    // 必须递归扫描 src/ui/paw_panel/**，避免后续拆分子目录后护栏静默失效。
    fn collect_paw_panel_rs(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        for entry in std::fs::read_dir(dir)
            .unwrap_or_else(|e| panic!("应能读取百宝袋源码目录 {dir:?}: {e}"))
        {
            let path = entry.expect("目录项").path();
            if path.is_dir() {
                collect_paw_panel_rs(&path, out);
            } else if path.extension().and_then(|s| s.to_str()) == Some("rs") {
                out.push(path);
            }
        }
    }
    let manifest_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut paw_sources = vec![manifest_dir.join("src").join("ui").join("paw_panel.rs")];
    collect_paw_panel_rs(
        &manifest_dir.join("src").join("ui").join("paw_panel"),
        &mut paw_sources,
    );
    assert!(paw_sources.len() >= 6, "应覆盖全部百宝袋子模块文件");
    for src_path in paw_sources {
        let content = std::fs::read_to_string(&src_path).expect("读取源码文件");
        assert!(
            !content.contains(".on_hover_text"),
            "{:?} 不应使用 .on_hover_text 悬浮提示",
            src_path.file_name()
        );
        assert!(!content.contains(".on_disabled_hover_text"));
        assert!(
            !content.contains("show_tooltip_for"),
            "{:?} 不应弹出 egui 原生 tooltip",
            src_path.file_name()
        );
    }
}

#[test]
fn classic_black_fluid_cloud_and_all_pages_world_class_verification() {
    use chrono::TimeZone;
    use pawkit::assist::ai_quota::{
        AiAccent, AiAccount, AiAccountSnapshot, AiAccountStatus, AiProvider, AiQuotaStateSnapshot,
        AiWalletSummary,
    };
    use pawkit::assist::calendar::{
        month_grid, CalendarConnectionStatus, CalendarEvent, CalendarSnapshot, CalendarSource,
        MeetingProvider,
    };
    use pawkit::assist::safe_clipboard::SafeClipboardService;
    use pawkit::care::{CityWeather, Pomodoro, WeatherAvailability, WeatherDay, WeatherPairSnapshot};
    use pawkit::config::{DailyState, DesktopSkinPreset, PawAnchorMode, PawTab, Settings};
    use pawkit::shell::env_sense::{MediaPlaybackState, MediaSnapshot};
    use pawkit::shell::native_stage::{resolve_top_paw_canvas, MonitorWorkArea};
    use pawkit::ui::paw_panel::{build_visual_pages, PawPanelState, TopFixedPawInput};
    use pawkit::ui::theme::DesktopSkinPalette;
    use std::collections::HashMap;

    fn flatten<'a>(shape: &'a egui::Shape, out: &mut Vec<&'a egui::Shape>) {
        match shape {
            egui::Shape::Vec(v) => {
                for item in v {
                    flatten(item, out);
                }
            }
            other => out.push(other),
        }
    }

    // 1. 验证默认皮肤为 FluidCloud（流光幻彩），且 ClassicBlack (#000000 零外边框) 与 FluidCloud 特性正常
    assert_eq!(Settings::default().desktop_skin, DesktopSkinPreset::FluidCloud);
    let classic = DesktopSkinPalette::classic_black();
    assert_eq!(classic.surface, egui::Color32::BLACK);
    assert!(classic.is_borderless_black && !classic.uses_backdrop_blur);
    assert_eq!(classic.outer_border, egui::Color32::TRANSPARENT);
    assert_eq!(classic.inner_rim, egui::Color32::TRANSPARENT);

    let fluid = DesktopSkinPalette::fluid_cloud();
    assert!(fluid.is_fluid_cloud && !fluid.uses_backdrop_blur && fluid.surface_glass.a() == 115);
    assert_eq!(fluid.outer_border, egui::Color32::TRANSPARENT);
    assert_eq!(fluid.inner_rim, egui::Color32::TRANSPARENT);

    let vpages = build_visual_pages(&PawTab::ALL, None, PawTab::Music);
    assert_eq!(vpages.len(), PawTab::ALL.len());

    let now = chrono_tz::Asia::Shanghai
        .with_ymd_and_hms(2026, 11, 24, 12, 52, 0)
        .single()
        .unwrap()
        .with_timezone(&chrono::Local);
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
    assert!(
        placement.win_w_pt >= 450.0 && placement.win_h_pt >= 380.0,
        "TopFixed 画布必须容纳 419pt 灵动岛展开宽度与高度: {placement:?}"
    );
    let bounds = egui::Rect::from_min_size(
        egui::Pos2::ZERO,
        egui::vec2(placement.win_w_pt, placement.win_h_pt),
    );
    let clip_svc = SafeClipboardService::start(false, || {});
    let weather = WeatherPairSnapshot {
        office: Some(CityWeather {
            city: "上海".into(),
            temp_c: 18.0,
            apparent_c: 17.0,
            wmo_code: 1,
            humidity_pct: Some(54),
            wind_kmh: Some(11.0),
            is_day: Some(true),
            sunrise: Some("2026-11-24T06:21".into()),
            sunset: Some("2026-11-24T16:55".into()),
            forecast: (0..7)
                .map(|i| WeatherDay {
                    date: now
                        .date_naive()
                        .checked_add_days(chrono::Days::new(i))
                        .unwrap(),
                    high_c: 18.0 + (i % 3) as f32,
                    low_c: 10.0 + (i % 2) as f32,
                    wmo_code: if i % 2 == 0 { 0 } else { 2 },
                    rain_pct: Some(10 + i as u8 * 5),
                })
                .collect(),
            ..Default::default()
        }),
        updated_at: Some("11-24 12:50".into()),
        availability: WeatherAvailability::Connected,
        ..Default::default()
    };
    let cal_snap = CalendarSnapshot {
        status: CalendarConnectionStatus::ConnectedLocal,
        status_message: "已就绪".into(),
        events: vec![CalendarEvent {
            uid: "local-demo-1".into(),
            title: "产品设计走查".into(),
            start_unix: now.timestamp() + 1800,
            end_unix: Some(now.timestamp() + 5400),
            all_day: false,
            location: "线上会议室".into(),
            source: CalendarSource::LocalJson,
            reminder_mins: Some(10),
            remind_at_start: false,
            meeting_provider: MeetingProvider::General,
            origin_key: None,
            created_by: None,
            user_modified: false,
        }],
        updated_at: Some("12:50".into()),
        last_error: None,
    };
    let media = MediaSnapshot {
        title: "空空如也".into(),
        artist: "任然".into(),
        source: "cloudmusic.exe".into(),
        playing: true,
        playback_state: MediaPlaybackState::Playing,
        has_timeline: true,
        position_secs: 42.0,
        duration_secs: 213.0,
        ..Default::default()
    };

    let ctx = egui::Context::default();
    pawkit::ui::theme::install_fonts_and_theme(&ctx);
    let mut settings = Settings {
        stage_scale: 1.0,
        paw_anchor_mode: PawAnchorMode::TopFixed,
        paw_reduce_motion: true,
        paw_enabled_tabs: PawTab::ALL.to_vec(),
        weather_enabled: true,
        calendar_enabled: true,
        safe_clipboard_enabled: true,
        ..Settings::default()
    };
    settings.ai_quota.enabled = true;
    let acc = AiAccount {
        id: "ds-green".into(),
        provider: AiProvider::DeepSeek,
        alias: "DeepSeek 绿".into(),
        enabled: true,
        target_balance: 100.0,
        accent: AiAccent::Green,
        ..AiAccount::default()
    };
    settings.ai_quota.selected_account_id = acc.id.clone();
    settings.ai_quota.accounts = vec![acc];

    let mut daily = DailyState {
        water_cups: 2,
        ..Default::default()
    };
    let mut panel = PawPanelState::default();
    let mut statuses = HashMap::new();
    statuses.insert(
        "ds-green".to_string(),
        AiAccountStatus::Live(AiAccountSnapshot {
            plan: "API 钱包".into(),
            updated_at_ts: now.timestamp() - 10,
            windows: Vec::new(),
            wallet: Some(AiWalletSummary {
                currency_symbol: "¥".into(),
                remaining: 88.0,
                granted: Some(18.0),
                topped_up: Some(70.0),
                today_spend: None,
                month_spend: None,
                unlimited: false,
            }),
            local_tokens: None,
        }),
    );
    panel.set_ai_quota_snapshot(AiQuotaStateSnapshot {
        statuses,
        refreshing: false,
        last_refresh_ts: Some(now.timestamp()),
    });

    let run_frame = |panel: &mut PawPanelState,
                         settings: &Settings,
                         daily: &mut DailyState,
                         events: Vec<egui::Event>,
                         cursor: Option<egui::Pos2>|
     -> (egui::FullOutput, egui::Rect) {
        let mut p_rect = egui::Rect::NOTHING;
        let mut raw = egui::RawInput {
            screen_rect: Some(bounds),
            events,
            ..Default::default()
        };
        raw.viewports
            .get_mut(&egui::ViewportId::ROOT)
            .unwrap()
            .native_pixels_per_point = Some(1.0);
        let out_f = ctx.run(raw, |ctx| {
            let fout = panel.render_top_fixed(
                ctx,
                TopFixedPawInput {
                    now,
                    settings,
                    daily,
                    pomo: Pomodoro::Idle,
                    sedentary_secs: 600.0,
                    weather: &weather,
                    clip_svc: &clip_svc,
                    recent_otps: &[],
                    media: Some(&media),
                    lyrics: None,
                    calendar: Some(&cal_snap),
                    unreads: &[],
                    active_bubble_kind: None,
                    gesture_owns_click: false,
                    is_top_fixed_mode: true,
                    top_presents: true,
                    placement,
                    cursor_in_window: cursor,
                    pointer_pressed: false,
                    pointer_down: false,
                    dt_anim: 0.02,
                    life_time: 2.0,
                },
            );
            p_rect = fout
                .interactive_rects
                .last()
                .copied()
                .unwrap_or(egui::Rect::NOTHING);
        });
        (out_f, p_rect)
    };

    // 验证 ClassicBlack 展开宽度，以及置物架和剪贴板的独立页码。
    panel.open_with_tab(Some(PawTab::Shelf), PawTab::Music);
    let mut last = None;
    let mut p_rect = egui::Rect::NOTHING;
    for _ in 0..4 {
        let (f, r) = run_frame(&mut panel, &settings, &mut daily, Vec::new(), None);
        last = Some(f);
        p_rect = r;
    }
    assert!(
        (415.0..=425.0).contains(&p_rect.width()),
        "标准舞台下灵动岛展开宽度应精确保持 419pt，实测={:?}",
        p_rect.width()
    );
    let f_shelf = last.unwrap();
    let mut flat = Vec::new();
    for cs in &f_shelf.shapes {
        flatten(&cs.shape, &mut flat);
    }
    assert!(flat.iter().any(|shape| matches!(
        shape,
        egui::Shape::Text(text) if text.galley.text() == "置物架"
    )));
    assert!(!flat.iter().any(|shape| matches!(
        shape,
        egui::Shape::Text(text) if text.galley.text() == "剪贴板"
    )));
    let strip = workbench_tab_strip(&f_shelf, p_rect, &ctx);
    let clip_dot_center = workbench_tab_point(
        &f_shelf, &ctx, strip, &PawTab::ALL, PawTab::Shelf, PawTab::Clipboard,
    );
    for pressed in [true, false] {
        let ev = vec![
            egui::Event::PointerMoved(clip_dot_center),
            egui::Event::PointerButton {
                pos: clip_dot_center,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            },
        ];
        run_frame(&mut panel, &settings, &mut daily, ev, Some(clip_dot_center));
    }
    assert_eq!(panel.active_tab, PawTab::Clipboard);

    // 每个分页都使用相同的流彩网格壳层（显式开启背景模糊时统一登记 Win11 实时毛玻璃区域）。
    settings.desktop_skin = DesktopSkinPreset::FluidCloud;
    settings.desktop_skin_blur_override = Some(true);
    pawkit::ui::theme::set_live_glass_blur(&ctx, true);
    for tab in PawTab::ALL {
        panel.open_with_tab(Some(tab), PawTab::Music);
        let (mut frame, _) = run_frame(&mut panel, &settings, &mut daily, Vec::new(), None);
        for _ in 0..2 {
            pawkit::ui::theme::begin_glass_blur_frame(&ctx);
            (frame, _) = run_frame(&mut panel, &settings, &mut daily, Vec::new(), None);
        }
        let panel_blurred = pawkit::ui::theme::take_glass_blur_pieces(&ctx)
            .iter()
            .any(|piece| piece.w > 360.0 && piece.h > 100.0);
        assert!(
            panel_blurred,
            "{tab:?} 流彩云境应统一登记 Win11 实时毛玻璃模糊区域"
        );
        let mut flat = Vec::new();
        for cs in &frame.shapes {
            flatten(&cs.shape, &mut flat);
        }
        assert!(
            flat.iter().any(|s| matches!(
                s,
                egui::Shape::Mesh(mesh)
                    if mesh.texture_id == egui::TextureId::default()
                        && mesh.vertices.len() >= 100
                        && mesh.calc_bounds().width() > 360.0
            )),
            "{tab:?} 应使用有羽化边缘的流彩网格壳层"
        );
    }

    pawkit::ui::theme::set_live_glass_blur(&ctx, false);

    // 5. 验证天气页点击「日出」磁贴进入正弦弧日照轨迹子页，再点「← 返回」返回
    settings.desktop_skin = DesktopSkinPreset::ClassicBlack;
    panel.open_with_tab(Some(PawTab::Weather), PawTab::Music);
    let mut weather_f = None;
    for _ in 0..3 {
        let (f, _) = run_frame(&mut panel, &settings, &mut daily, Vec::new(), None);
        weather_f = Some(f);
    }
    let weather_out = weather_f.unwrap();
    let mut w_flat = Vec::new();
    for cs in &weather_out.shapes {
        flatten(&cs.shape, &mut w_flat);
    }
    let sunrise_pt = w_flat
        .iter()
        .find_map(|s| match s {
            egui::Shape::Text(t) if t.galley.text().starts_with("日出") => {
                Some(t.visual_bounding_rect().center())
            }
            _ => None,
        })
        .expect("天气页实况卡应显示可点击的「日出 HH:MM」入口");
    for pressed in [true, false] {
        let ev = vec![
            egui::Event::PointerMoved(sunrise_pt),
            egui::Event::PointerButton {
                pos: sunrise_pt,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            },
        ];
        run_frame(&mut panel, &settings, &mut daily, ev, Some(sunrise_pt));
    }
    let (solar_f, _) = run_frame(&mut panel, &settings, &mut daily, Vec::new(), None);
    let mut s_flat = Vec::new();
    for cs in &solar_f.shapes {
        flatten(&cs.shape, &mut s_flat);
    }
    assert!(
        s_flat.iter().any(|s| matches!(
            s,
            egui::Shape::Text(t) if t.galley.text().contains("日照已过")
        )),
        "点击日出磁贴后应进入日出日落正弦弧轨迹子页"
    );
    let back_pt = s_flat
        .iter()
        .find_map(|s| match s {
            egui::Shape::Text(t) if t.galley.text().contains("← 返回") => {
                Some(t.visual_bounding_rect().center())
            }
            _ => None,
        })
        .expect("日照子页应显示「← 返回」按钮");
    for pressed in [true, false] {
        let ev = vec![
            egui::Event::PointerMoved(back_pt),
            egui::Event::PointerButton {
                pos: back_pt,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            },
        ];
        run_frame(&mut panel, &settings, &mut daily, ev, Some(back_pt));
    }

    // 6. 验证 7x6 月历网格与 AI 额度自定义配色渲染
    assert_eq!(month_grid(now.date_naive()).len(), 42);
    panel.open_with_tab(Some(PawTab::Calendar), PawTab::Music);
    let (cal_f, _) = run_frame(&mut panel, &settings, &mut daily, Vec::new(), None);
    let mut cal_flat = Vec::new();
    for cs in &cal_f.shapes {
        flatten(&cs.shape, &mut cal_flat);
    }
    assert!(
        cal_flat.iter().any(|s| matches!(
            s,
            egui::Shape::Text(t) if t.galley.text().contains("产品设计走查")
        )),
        "日程月历右侧日程流应展示当天本机日程「产品设计走查」"
    );

    panel.open_with_tab(Some(PawTab::AiQuota), PawTab::Music);
    let (ai_f, _) = run_frame(&mut panel, &settings, &mut daily, Vec::new(), None);
    let mut ai_flat = Vec::new();
    for cs in &ai_f.shapes {
        flatten(&cs.shape, &mut ai_flat);
    }
    assert!(
        ai_flat.iter().any(|s| matches!(
            s,
            egui::Shape::Text(t) if t.galley.text().contains("¥88.00")
        )),
        "AI 额度页应渲染自定义配色账号余额读数"
    );
}
