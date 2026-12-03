mod capsule_lyric_tests {
    use super::super::{CapsuleLyricRoll, TimedCaption};

    fn line(index: usize, text: &str, phase: f32, position: f64) -> TimedCaption<'_> {
        TimedCaption { index, text, phase, position, offset_ms: 0 }
    }


    #[test]
    fn compact_short_lyrics_and_timed_segments_share_the_same_center() {
        use super::super::{
            egui, paint_music_caption, tfont_w, Color32, Id, Pos2, Rect, Surface, TypeRole, Vec2,
            Weight,
        };
        let ctx = egui::Context::default();
        crate::ui::theme::install_fonts_and_theme(&ctx);
        let bounds = Rect::from_min_size(Pos2::new(52.0, 12.0), Vec2::new(140.0, 25.0));
        for (line, phase) in [
            ("如此坚决", Some(0.15)),
            ("一段很长的歌词会在句内依照播放进度切换到后面", Some(0.85)),
            ("试听曲目", None),
        ] {
            let output = ctx.run(egui::RawInput::default(), |ctx| {
                let painter = ctx.layer_painter(egui::LayerId::background());
                paint_music_caption(
                    &painter, Id::new("test-centered-caption"), bounds, line,
                    tfont_w(Surface::Panel, TypeRole::Body, Weight::Medium, 1.0),
                    Color32::WHITE,
                    true,
                    phase,
                    true,
                );
            });
            let text = output.shapes.iter().find_map(|item| match &item.shape {
                egui::Shape::Text(text) => Some(text.visual_bounding_rect()),
                _ => None,
            }).expect("caption should draw");
            assert!((text.center().x - bounds.center().x).abs() <= 0.75);
            assert!(bounds.expand(1.0).contains_rect(text));
        }
    }

    #[test]
    fn capsule_lyric_roll_freezes_outgoing_segment_until_the_shift_finishes() {
        let first = line(3, "第一句", 0.8, 8.0);
        let mut roll = CapsuleLyricRoll::new("song", &first, 10.0);
        roll.observe("song", &line(4, "第二句", 0.05, 8.04), 10.04);
        let outgoing = roll.outgoing.as_ref().unwrap();
        assert_eq!(outgoing.text, first.text);
        assert_eq!(outgoing.phase, first.phase);
        let started = roll.started;

        roll.observe("song", &line(4, "第二句", 0.5, 8.13), 10.13);
        assert_eq!(roll.started, started);
        assert!(roll.outgoing.is_some());
        roll.observe("song", &line(4, "第二句", 0.6, 8.26), 10.26);
        assert!(roll.outgoing.is_none());
    }

    #[test]
    fn capsule_lyric_roll_keeps_only_the_latest_after_seek_or_track_change() {
        let mut roll = CapsuleLyricRoll::new("first", &line(1, "甲", 0.9, 1.0), 10.0);
        roll.observe("first", &line(2, "乙", 0.1, 1.02), 10.02);
        assert!(roll.outgoing.is_some());
        roll.observe("first", &line(3, "丙", 0.1, 1.05), 10.05);
        assert!(roll.outgoing.is_none());
        assert_eq!(roll.current.text, "丙");

        roll.observe("first", &line(4, "丁", 0.1, 30.0), 10.08);
        assert!(roll.outgoing.is_none());
        roll.observe("second", &line(5, "新歌", 0.0, 30.03), 10.11);
        assert!(roll.outgoing.is_none());
        roll.observe("second", &line(6, "展开期间切句", 0.0, 31.0), 11.08);
        assert!(roll.outgoing.is_none());
        assert_eq!(roll.current.index, 6);
    }

    #[test]
    fn karaoke_caption_sweeps_dual_layer_when_playing_and_respects_pause_and_reduce_motion() {
        use super::super::{
            egui, paint_capsule_caption, paint_music_caption, tfont_w, Color32, Id, MediaSnapshot,
            Pos2, Rect, Settings, Surface, TypeRole, Vec2, Weight,
        };
        use crate::assist::lyrics::{parse_lrc, LyricsSnapshot, SyncState};

        let ctx = egui::Context::default();
        crate::ui::theme::install_fonts_and_theme(&ctx);
        let bounds = Rect::from_min_size(Pos2::new(40.0, 10.0), Vec2::new(160.0, 24.0));
        let font = tfont_w(Surface::Panel, TypeRole::Body, Weight::Medium, 1.0);

        // Mid-sweep (!reduce_motion): emits base full-width text + clipped sung highlight layer
        let mut mid_animate = false;
        let mid_out = ctx.run(egui::RawInput::default(), |ctx| {
            let painter = ctx.layer_painter(egui::LayerId::background());
            mid_animate = paint_music_caption(
                &painter,
                Id::new("test-karaoke-mid"),
                bounds,
                "星光落下",
                font.clone(),
                Color32::WHITE,
                false,
                Some(0.5),
                true,
            );
        });
        assert!(mid_animate);
        let text_shapes: Vec<_> = mid_out
            .shapes
            .iter()
            .filter_map(|item| match &item.shape {
                egui::Shape::Text(text) => Some((item.clip_rect, text.visual_bounding_rect())),
                _ => None,
            })
            .collect();
        assert_eq!(text_shapes.len(), 2, "mid-sweep should emit unsung + clipped sung layer");
        assert!(text_shapes[1].0.width() < text_shapes[0].0.width());
        assert!((text_shapes[0].1.center().x - bounds.center().x).abs() <= 0.75);
        assert!((text_shapes[1].1.center().x - bounds.center().x).abs() <= 0.75);

        // Reduce motion: single layer, no continuous animation
        let mut rm_animate = true;
        let rm_out = ctx.run(egui::RawInput::default(), |ctx| {
            let painter = ctx.layer_painter(egui::LayerId::background());
            rm_animate = paint_music_caption(
                &painter,
                Id::new("test-karaoke-rm"),
                bounds,
                "星光落下",
                font.clone(),
                Color32::WHITE,
                true,
                Some(0.5),
                true,
            );
        });
        assert!(!rm_animate);
        let rm_count = rm_out
            .shapes
            .iter()
            .filter(|item| matches!(&item.shape, egui::Shape::Text(_)))
            .count();
        assert_eq!(rm_count, 1);

        // Paused capsule caption: keeps frozen karaoke sweep without forcing animation
        let paused_media = MediaSnapshot {
            title: "Test".into(),
            playing: false,
            has_timeline: true,
            position_secs: 2.0,
            duration_secs: 20.0,
            ..Default::default()
        };
        let lyrics = LyricsSnapshot {
            track_key: paused_media.track_key(),
            sync_state: SyncState::Synced,
            doc: Some(parse_lrc("[00:01.00]第一句歌词\n[00:03.00]第二句歌词")),
            ..Default::default()
        };
        let settings = Settings {
            lyrics_enabled: true,
            paw_reduce_motion: false,
            ..Default::default()
        };
        let mut paused_animate = true;
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            let painter = ctx.layer_painter(egui::LayerId::background());
            paused_animate = paint_capsule_caption(
                &painter,
                Id::new("test-karaoke-paused"),
                bounds,
                &paused_media,
                Some(&lyrics),
                &settings,
                font.clone(),
                Color32::WHITE,
            );
        });
        assert!(!paused_animate, "paused capsule lyric should not force continuous repaint");
    }
}

mod music_tab_ui_tests {
    use super::super::*;
    use crate::assist::lyrics::{LyricLine, LyricsDoc, LyricsSnapshot, SyncState};
    use crate::config::DesktopSkinPreset;
    use crate::shell::native_stage::{resolve_top_paw_canvas, MonitorWorkArea};
    use chrono::{Local, TimeZone};

    fn collect_texts_rec(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
        match shape {
            egui::Shape::Text(text) => {
                out.push((text.galley.text().to_owned(), text.visual_bounding_rect()));
            }
            egui::Shape::Vec(shapes) => {
                for item in shapes {
                    collect_texts_rec(item, out);
                }
            }
            _ => {}
        }
    }

    fn visible_texts(frame: &egui::FullOutput) -> Vec<(String, Rect)> {
        let mut out = Vec::new();
        for clipped in &frame.shapes {
            let mut sub = Vec::new();
            collect_texts_rec(&clipped.shape, &mut sub);
            out.extend(
                sub.into_iter()
                    .filter(|(_, rect)| clipped.clip_rect.expand(0.9).contains_rect(*rect)),
            );
        }
        out
    }

    #[test]
    fn music_tab_shares_timeline_metadata_and_unclipped_lyrics_across_themes() {
        let ctx = egui::Context::default();
        crate::ui::theme::install_fonts_and_theme(&ctx);
        let now = Local.with_ymd_and_hms(2026, 11, 24, 2, 30, 0).unwrap();
        let mut daily = DailyState::default();
        let clip_svc = SafeClipboardService::start(false, || {});
        let weather = WeatherPairSnapshot::default();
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
        let bounds =
            Rect::from_min_size(Pos2::ZERO, Vec2::new(placement.win_w_pt, placement.win_h_pt));

        let settings = Settings {
            paw_anchor_mode: PawAnchorMode::TopFixed,
            paw_default_tab: PawTab::Music,
            paw_reduce_motion: true,
            lyrics_enabled: true,
            desktop_skin: DesktopSkinPreset::MochaNight,
            ..Default::default()
        };
        let untitled_media = MediaSnapshot {
            title: " \t".into(),
            source: "cloudmusic.exe".into(),
            playing: true,
            volume: Some((64, false)),
            ..Default::default()
        };
        for media in [None, Some(&untitled_media)] {
            let mut panel = PawPanelState::default();
            panel.open_with_tab(Some(PawTab::Music), PawTab::Music);
            panel.set_music_lyrics_expanded(true);
            let mut empty_frame = egui::FullOutput::default();
            let mut empty_panel = Rect::NOTHING;
            for _ in 0..3 {
                empty_frame = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(bounds),
                        ..Default::default()
                    },
                    |ctx| {
                        let output = panel.render_top_fixed(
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
                                media,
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
                        empty_panel = output.interactive_rects[0];
                    },
                );
            }
            let empty_texts = visible_texts(&empty_frame);
            assert!(empty_texts.iter().any(|(text, _)| text == "音乐"));
            let no_music_rect = empty_texts
                .iter()
                .find(|(text, _)| text == "暂无音乐")
                .expect("无曲目歌词位应展示「暂无音乐」")
                .1;
            assert!(empty_panel.contains_rect(no_music_rect));
            assert!(!empty_texts.iter().any(|(text, _)| {
                ["暂无播放", "暂无曲目信息", "64%", "00:00", "--:--"].contains(&text.as_str())
            }));
            let theme = music_empty_theme(settings.desktop_skin, active_desktop_skin(&ctx));
            let sleeve = empty_frame.shapes.iter().find_map(|clipped| match &clipped.shape {
                egui::Shape::Rect(shape)
                    if shape.fill == theme.sleeve_bottom
                        && (40.0..=56.0).contains(&shape.rect.width()) =>
                {
                    Some(shape.rect)
                }
                _ => None,
            }).expect("空态应绘制左侧唱片封套");
            assert!(empty_panel.contains_rect(sleeve));
            assert!(
                sleeve.right() < empty_panel.center().x,
                "空态唱片封套应落在左侧封面槽内: {sleeve:?} vs {empty_panel:?}"
            );
            assert!(
                no_music_rect.left() > sleeve.right(),
                "「暂无音乐」应位于封面右侧歌词槽: {no_music_rect:?} vs {sleeve:?}"
            );
            assert!(
                no_music_rect.top() > sleeve.top() + 12.0,
                "右侧顶部信息区应保留留白: {no_music_rect:?} vs {sleeve:?}"
            );
        }

        // 2. 检查所有皮肤在两档缩放下的歌词排版。
        let media = MediaSnapshot {
            title: "山海有归期".into(),
            artist: "高骏生/陆怡雯、吕帅".into(),
            source: "cloudmusic.exe".into(),
            playing: false,
            has_timeline: true,
            duration_secs: 177.0,
            position_secs: 129.0,
            volume: Some((64, false)),
            ..Default::default()
        };
        let lyrics = LyricsSnapshot {
            track_key: media.track_key(),
            sync_state: SyncState::Synced,
            show_translation: true,
            doc: Some(LyricsDoc {
                synced: true,
                instrumental: false,
                source_label: "netease".into(),
                line_words: Vec::new(),
                lines: vec![
                    LyricLine {
                        time_secs: 120.0,
                        text: "穿过晚风吹拂的长街".into(),
                        translation: None,
                    },
                    LyricLine {
                        time_secs: 126.0,
                        text: "把漫长旅途里的星光都写成同一首歌唱给你听".into(),
                        translation: Some(
                            "Writing every starlight along the journey into one song".into(),
                        ),
                    },
                    LyricLine {
                        time_secs: 135.0,
                        text: "下一段旋律轻轻响起".into(),
                        translation: None,
                    },
                ],
            }),
            ..Default::default()
        };

        for (skin_preset, scale) in DesktopSkinPreset::ALL
            .into_iter()
            .flat_map(|preset| [0.65_f32, 1.0].map(|scale| (preset, scale)))
        {
            let mut panel = PawPanelState::default();
            panel.open_with_tab(Some(PawTab::Music), PawTab::Music);
            panel.lyrics_expanded = true;
            let scaled_settings = Settings {
                stage_scale: scale,
                desktop_skin: skin_preset,
                lyrics_offset_ms: 100,
                ..settings.clone()
            };
            let mut frame = egui::FullOutput::default();
            let mut out = PawFrameOutput::default();
            for _ in 0..3 {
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
                                settings: &scaled_settings,
                                daily: &mut daily,
                                pomo: Pomodoro::Idle,
                                sedentary_secs: 0.0,
                                weather: &weather,
                                clip_svc: &clip_svc,
                                recent_otps: &[],
                                media: Some(&media),
                                lyrics: Some(&lyrics),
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
            let texts = visible_texts(&frame);
            assert!(
                !texts.iter().any(|(t, _)| t.contains("已暂停") || t.contains("播放中")),
                "绝不渲染已暂停/播放中徽标 (scale={scale}, skin={skin_preset:?})"
            );
            assert!(
                !texts.iter().any(|(t, _)| t.contains("时间偏移") || t.ends_with("0.1s") || t == "归零"),
                "展开歌词只显示歌词内容 (scale={scale}, skin={skin_preset:?})"
            );
            let card_panel = out
                .interactive_rects
                .iter()
                .copied()
                .max_by(|a, b| a.height().total_cmp(&b.height()))
                .expect("音乐面板交互区");
            assert!(
                texts.iter().any(|(text, _)| text == "高骏生 / 陆怡雯 / 吕帅 · 网易云音乐"),
                "歌手和来源应同排显示 (scale={scale}, skin={skin_preset:?}): {texts:?}"
            );
            let music_theme = music_page_theme(skin_preset, active_desktop_skin(&ctx));

            if skin_preset == DesktopSkinPreset::FluidCloud {
                let accent_border = music_theme.lyric_button_border;
                assert!(frame.shapes.iter().any(|clipped| matches!(
                    &clipped.shape,
                    egui::Shape::Rect(shape) if shape.stroke.color == accent_border
                )), "描边色仍用于已开启的歌词按钮");
                assert!(!frame.shapes.iter().any(|clipped| matches!(
                    &clipped.shape,
                    egui::Shape::LineSegment { points, stroke }
                        if stroke.color == accent_border
                            && (points[0].y - points[1].y).abs() < 0.1
                            && (points[0].x - points[1].x).abs() > card_panel.width() * 0.5
                )), "展开歌词上下不应绘制香槟色横线 (scale={scale})");
            }

            let elapsed = texts
                .iter()
                .find(|(t, _)| t == "02:09")
                .unwrap_or_else(|| panic!("左侧时间码应完整可见 (scale={scale})"))
                .1;
            let remain = texts
                .iter()
                .find(|(t, _)| t == "-00:48")
                .unwrap_or_else(|| panic!("右侧剩余时间码应完整可见 (scale={scale})"))
                .1;
            assert!(
                (elapsed.center().y - remain.center().y).abs() < 1.0,
                "左右时间码应水平精准对齐 (<1.0px)"
            );
            let rail = frame.shapes.iter().find_map(|clipped| match &clipped.shape {
                egui::Shape::Rect(shape)
                    if (2.4..6.0).contains(&shape.rect.height())
                        && shape.rect.width() > 125.0
                        && shape.fill == music_theme.track
                        && shape.rect.bottom() < elapsed.top() =>
                {
                    Some(shape.rect)
                }
                _ => None,
            });
            assert!(
                rail.is_some(),
                "应找到对应主题的进度条与时间码排布 (scale={scale}, skin={skin_preset:?})"
            );

            assert!(
                texts.iter().any(|(t, _)| t == "歌词") && texts.iter().any(|(t, _)| t == "64%"),
                "展开歌词后底部歌词与音量按钮均应完整可见 (scale={scale}): {texts:?}"
            );
            assert!(
                !texts.iter().any(|(t, _)| t == "岛上歌词"),
                "音乐页应隐藏顶部音乐栏开关 (scale={scale}): {texts:?}"
            );
            assert!(
                !frame.shapes.iter().any(|clipped| match &clipped.shape {
                    egui::Shape::Rect(rect) => {
                        rect.rect.width() <= 14.0
                            && rect.rect.height() >= 28.0
                            && rect.rect.left() > card_panel.right() - 18.0
                            && card_panel.contains_rect(rect.rect)
                    }
                    _ => false,
                }),
                "展开歌词时不应出现纵向滚动条 (scale={scale})"
            );
        }
    }

    fn flatten_shapes_rec<'a>(shape: &'a egui::Shape, out: &mut Vec<&'a egui::Shape>) {
        match shape {
            egui::Shape::Vec(shapes) => {
                for item in shapes {
                    flatten_shapes_rec(item, out);
                }
            }
            other => out.push(other),
        }
    }

    #[test]
    fn music_idle_layout_renders_artwork_lyrics_and_dimmed_controls_across_themes() {
        let ctx = egui::Context::default();
        crate::ui::theme::install_fonts_and_theme(&ctx);
        let now = Local.with_ymd_and_hms(2026, 11, 24, 10, 30, 0).unwrap();
        let mut daily = DailyState::default();
        let clip_svc = SafeClipboardService::start(false, || {});
        let weather = WeatherPairSnapshot::default();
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
        let bounds =
            Rect::from_min_size(Pos2::ZERO, Vec2::new(placement.win_w_pt, placement.win_h_pt));

        let themes = [
            DesktopSkinPreset::ClassicBlack,
            DesktopSkinPreset::MochaNight,
            DesktopSkinPreset::FluidCloud,
            DesktopSkinPreset::MistMica,
            DesktopSkinPreset::WarmPorcelain,
            DesktopSkinPreset::SakuraMist,
        ];

        for (skin_preset, scale) in themes
            .into_iter()
            .flat_map(|preset| [0.65_f32, 1.0].map(|scale| (preset, scale)))
        {
            let mut panel = PawPanelState::default();
            panel.open_with_tab(Some(PawTab::Music), PawTab::Music);
            let settings = Settings {
                stage_scale: scale,
                desktop_skin: skin_preset,
                paw_anchor_mode: PawAnchorMode::TopFixed,
                paw_default_tab: PawTab::Music,
                paw_reduce_motion: true,
                lyrics_enabled: true,
                ..Default::default()
            };
            let mut frame = egui::FullOutput::default();
            let mut out = PawFrameOutput::default();
            for _ in 0..3 {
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

            let card_panel = out
                .interactive_rects
                .iter()
                .copied()
                .max_by(|a, b| a.height().total_cmp(&b.height()))
                .expect("空态音乐面板应有交互区");
            let theme = music_empty_theme(skin_preset, active_desktop_skin(&ctx));
            for color in [
                theme.sleeve_rim,
                theme.lyric_text,
                theme.control_ink,
                theme.play_fill,
                theme.play_icon,
                theme.pill_fill,
                theme.track,
            ] {
                assert_eq!(color.a(), 255, "空态音乐色板必须完全不透明 (skin={skin_preset:?})");
            }

            let mut flat = Vec::new();
            for clipped in &frame.shapes {
                flatten_shapes_rec(&clipped.shape, &mut flat);
            }

            // 1. 左侧黑胶与封套插图完整落于左栏且边线满足不透明 >= 1px 约束
            let sleeve = flat
                .iter()
                .find_map(|shape| match shape {
                    egui::Shape::Rect(rect)
                        if rect.fill == theme.sleeve_bottom
                            && (40.0..=56.0).contains(&rect.rect.width()) =>
                    {
                        Some(rect.rect)
                    }
                    _ => None,
                })
                .unwrap_or_else(|| {
                    panic!("应绘制左侧黑胶封套 (skin={skin_preset:?}, scale={scale})")
                });
            assert!(
                card_panel.contains_rect(sleeve) && sleeve.right() < card_panel.center().x,
                "唱片封套应完整位于左栏 (skin={skin_preset:?}, scale={scale}): {sleeve:?} vs {card_panel:?}"
            );
            let has_vinyl_label = flat.iter().any(|shape| match shape {
                egui::Shape::Circle(circle) => {
                    circle.fill == Color32::from_rgb(248, 244, 237)
                        && circle.center.x > sleeve.center().x
                        && card_panel.contains(circle.center)
                }
                _ => false,
            });
            assert!(
                has_vinyl_label,
                "应绘制从封套右侧探出的黑胶唱片 (skin={skin_preset:?}, scale={scale})"
            );

            // 2. 右侧顶部留白、歌词位显示放大后的「暂无音乐」且无越界
            let d_s = stage_ui_scale(scale).min(1.08);
            let texts = visible_texts(&frame);
            let no_music = texts
                .iter()
                .find(|(text, _)| text == "暂无音乐")
                .unwrap_or_else(|| {
                    panic!("歌词位应展示「暂无音乐」(skin={skin_preset:?}, scale={scale}): {texts:?}")
                })
                .1;
            assert!(
                card_panel.contains_rect(no_music)
                    && no_music.left() > sleeve.right()
                    && no_music.top() > sleeve.top() + 12.0,
                "「暂无音乐」应位于右侧信息区留白下方 (skin={skin_preset:?}, scale={scale}): {no_music:?} vs {sleeve:?}"
            );
            assert!(
                no_music.height() >= 16.0 * d_s,
                "「暂无音乐」应采用放大后的清晰字号 (>= 16.0*s, s={d_s}) (skin={skin_preset:?}, scale={scale}): {no_music:?}"
            );
            for (text, rect) in &texts {
                if card_panel.expand(2.0).contains(rect.center()) {
                    assert!(
                        rect.right() <= card_panel.right() + 1.0
                            && rect.bottom() <= card_panel.bottom() + 1.0,
                        "文本 {text:?} 越出音乐面板 (skin={skin_preset:?}, scale={scale}): {rect:?} vs {card_panel:?}"
                    );
                }
            }

            // 3. 淡显进度轨与淡显播控按钮（⏮ / ▶ / ⏭）完整落于面板内且与「暂无音乐」无重叠
            let idle_track = flat
                .iter()
                .find_map(|shape| match shape {
                    egui::Shape::Rect(rect)
                        if rect.fill == theme.track
                            && (2.4..=6.0).contains(&rect.rect.height())
                            && rect.rect.width() > 100.0
                            && card_panel.contains_rect(rect.rect) =>
                    {
                        Some(rect.rect)
                    }
                    _ => None,
                })
                .unwrap_or_else(|| {
                    panic!("右侧应绘制淡显空进度轨 (skin={skin_preset:?}, scale={scale})")
                });
            assert!(
                idle_track.top() > no_music.bottom() + 2.0 * d_s,
                "「暂无音乐」不得与淡显进度轨重叠或紧贴 (skin={skin_preset:?}, scale={scale}): no_music={no_music:?} track={idle_track:?}"
            );

            let play_circle = flat
                .iter()
                .find_map(|shape| match shape {
                    egui::Shape::Circle(circle)
                        if circle.fill == theme.play_fill
                            && (14.0..=18.5).contains(&circle.radius) =>
                    {
                        Some((circle.center, circle.radius))
                    }
                    _ => None,
                })
                .unwrap_or_else(|| {
                    panic!("应绘制淡显播放圆钮 (skin={skin_preset:?}, scale={scale})")
                });
            let play_bounds =
                Rect::from_center_size(play_circle.0, Vec2::splat(play_circle.1 * 2.0));
            assert!(
                card_panel.contains_rect(play_bounds),
                "播放按钮不得溢出面板 (skin={skin_preset:?}, scale={scale}): {play_bounds:?} vs {card_panel:?}"
            );
            let has_play_tri = flat.iter().any(|shape| match shape {
                egui::Shape::Path(path) => {
                    path.closed
                        && path.points.len() == 3
                        && path.fill == theme.play_icon
                        && path.visual_bounding_rect().center().distance(play_circle.0) < 5.0
                }
                _ => false,
            });
            assert!(
                has_play_tri,
                "淡显播放钮内应绘制 ▶ 图标 (skin={skin_preset:?}, scale={scale})"
            );

            let skip_centers: Vec<Pos2> = flat
                .iter()
                .filter_map(|shape| match shape {
                    egui::Shape::Path(path)
                        if path.closed
                            && path.points.len() == 3
                            && path.fill == theme.control_ink
                            && (path.visual_bounding_rect().center().y - play_circle.0.y).abs()
                                < 4.0
                            && card_panel.contains_rect(path.visual_bounding_rect()) =>
                    {
                        Some(path.visual_bounding_rect().center())
                    }
                    _ => None,
                })
                .collect();
            let prev_center = skip_centers
                .iter()
                .copied()
                .find(|p| p.x < play_circle.0.x - 15.0)
                .unwrap_or_else(|| {
                    panic!("应绘制淡显上一首按钮 ⏮ (skin={skin_preset:?}, scale={scale})")
                });
            let next_center = skip_centers
                .iter()
                .copied()
                .find(|p| p.x > play_circle.0.x + 15.0)
                .unwrap_or_else(|| {
                    panic!("应绘制淡显下一首按钮 ⏭ (skin={skin_preset:?}, scale={scale})")
                });

            // 4. 不应出现纵向滚动条，且所有胶囊/卡片描边保持不透明且 >= 1px
            assert!(
                !flat.iter().any(|shape| match shape {
                    egui::Shape::Rect(rect) => {
                        rect.rect.width() <= 14.0
                            && rect.rect.height() >= 28.0
                            && rect.rect.left() > card_panel.right() - 18.0
                            && card_panel.contains_rect(rect.rect)
                    }
                    _ => false,
                }),
                "空态音乐页不应出现纵向滚动条 (skin={skin_preset:?}, scale={scale})"
            );
            for shape in &flat {
                if let egui::Shape::Rect(r) = shape {
                    if r.stroke.width > 0.0 && r.rect.width() >= 22.0 && r.rect.width() < 360.0 {
                        assert!(
                            r.stroke.width >= 0.99 && r.stroke.color.a() == 255,
                            "空态音乐页描边必须 >=1px 且完全不透明 (skin={skin_preset:?}, scale={scale}): rect={:?} stroke={:?}",
                            r.rect,
                            r.stroke
                        );
                    }
                }
            }

            // 5. 空态点击淡显控件不触发切歌/播放指令；暂停曲目点击播放仍正常恢复
            if skin_preset == DesktopSkinPreset::MochaNight && (scale - 1.0).abs() < 0.01 {
                let pointer_button = |pos: Pos2, pressed: bool| {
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
                for target in [prev_center, play_circle.0, next_center] {
                    for pressed in [true, false] {
                        let mut click_out = PawFrameOutput::default();
                        let _ = ctx.run(
                            egui::RawInput {
                                screen_rect: Some(bounds),
                                events: pointer_button(target, pressed),
                                ..Default::default()
                            },
                            |ctx| {
                                click_out = panel.render_top_fixed(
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
                                        cursor_in_window: Some(target),
                                        pointer_pressed: pressed,
                                        pointer_down: pressed,
                                        dt_anim: 1.0 / 60.0,
                                        life_time: 1.1,
                                    },
                                );
                            },
                        );
                        assert!(
                            !click_out
                                .commands
                                .iter()
                                .any(|c| matches!(c, StageCommand::MediaControl(_))),
                            "无曲目时点击淡显控件不应发出播控指令: {:?}",
                            click_out.commands
                        );
                    }
                }

                let paused_media = MediaSnapshot {
                    title: "暂停测试曲".into(),
                    artist: "测试歌手".into(),
                    source: "cloudmusic.exe".into(),
                    playing: false,
                    has_timeline: true,
                    duration_secs: 180.0,
                    position_secs: 42.0,
                    ..Default::default()
                };
                let mut paused_frame = egui::FullOutput::default();
                for _ in 0..3 {
                    paused_frame = ctx.run(
                        egui::RawInput {
                            screen_rect: Some(bounds),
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
                                    media: Some(&paused_media),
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
                }
                let active_theme = music_page_theme(skin_preset, active_desktop_skin(&ctx));
                let mut paused_flat = Vec::new();
                for clipped in &paused_frame.shapes {
                    flatten_shapes_rec(&clipped.shape, &mut paused_flat);
                }
                let active_play = paused_flat
                    .iter()
                    .find_map(|shape| match shape {
                        egui::Shape::Circle(circle)
                            if circle.fill == active_theme.accent
                                && (14.0..=18.5).contains(&circle.radius) =>
                        {
                            Some(circle.center)
                        }
                        _ => None,
                    })
                    .expect("暂停曲目应保留可交互播放钮");
                let mut resume_cmds = Vec::new();
                for pressed in [true, false] {
                    let _ = ctx.run(
                        egui::RawInput {
                            screen_rect: Some(bounds),
                            events: pointer_button(active_play, pressed),
                            ..Default::default()
                        },
                        |ctx| {
                            let click_out = panel.render_top_fixed(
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
                                    lyrics: None,
                                    calendar: None,
                                    unreads: &[],
                                    active_bubble_kind: None,
                                    gesture_owns_click: false,
                                    is_top_fixed_mode: true,
                                    top_presents: true,
                                    placement,
                                    cursor_in_window: Some(active_play),
                                    pointer_pressed: pressed,
                                    pointer_down: pressed,
                                    dt_anim: 1.0 / 60.0,
                                    life_time: 1.3,
                                },
                            );
                            resume_cmds.extend(click_out.commands);
                        },
                    );
                }
                assert!(
                    resume_cmds
                        .iter()
                        .any(|c| matches!(c, StageCommand::MediaControl(MediaTransport::Toggle))),
                    "暂停曲目点击播放钮应能继续播放: {resume_cmds:?}"
                );
            }
        }
    }
}
