use super::fluid_cloud::TINT_FADE_SECS;
use super::weather_art::{WeatherPalette, WeatherTier};
use super::weather_art_parts::build_cumulus_contour;
use super::*;
use crate::config::{DesktopSkinPreset, PawTab};
use crate::ui::theme::{wcag_contrast, DesktopSkinPalette};
use eframe::egui::{self, Color32, Pos2, Rect, Vec2};
use std::f32::consts::{PI, TAU};

#[test]
fn domain_colors_keep_wcag_contrast_across_all_tabs_and_skins() {
    for preset in DesktopSkinPreset::ALL {
        let skin = DesktopSkinPalette::resolve(preset, 12 * 60, false);
        for tab in PawTab::ALL {
            let dom = page_domain_colors(tab, &skin);
            assert!(
                wcag_contrast(dom.accent, skin.surface) >= 4.5,
                "{preset:?} {tab:?} accent vs surface 对比度不足"
            );
            assert!(
                wcag_contrast(dom.accent, dom.card_bg) >= 4.5,
                "{preset:?} {tab:?} accent vs card_bg 对比度不足"
            );
            assert!(
                wcag_contrast(dom.accent_pill_fg, dom.accent_pill_bg) >= 4.5,
                "{preset:?} {tab:?} pill fg/bg 对比度不足"
            );
        }
        for extra in [
            focus_break_domain_colors(&skin),
            sedentary_overdue_domain_colors(&skin),
        ] {
            assert!(wcag_contrast(extra.accent, skin.surface) >= 4.5);
            assert!(wcag_contrast(extra.accent_pill_fg, extra.accent_pill_bg) >= 4.5);
        }
    }
}

#[test]
fn fluid_cloud_smooth_crossfade_and_antialiased_feather_mesh() {
    let mut fluid = FluidCloud::new();
    let c0 = fluid.compose(40.0, 12.0, 163.0, 30.0, 0.0);
    let mx = c0.r().max(c0.g()).max(c0.b()) as i32;
    let mn = c0.r().min(c0.g()).min(c0.b()) as i32;
    assert!(mx - mn <= 8, "收起态中性底色偏应 <= 8: {c0:?}");

    fluid.advance(1.0, 0.016);
    fluid.set_tint([0.9, 0.2, 0.2]);
    fluid.advance(1.0 + TINT_FADE_SECS, 0.016);
    fluid.set_tint([0.2, 0.8, 0.4]);
    let lum = |c: Color32| c.r() as i32 + c.g() as i32 + c.b() as i32;
    let mut prev = lum(fluid.compose(60.0, 10.0, 419.0, 140.0, 1.0));
    for _ in 0..40 {
        fluid.advance(fluid.t + 0.016, 0.016);
        let cur = lum(fluid.compose(60.0, 10.0, 419.0, 140.0, 1.0));
        assert!((cur - prev).abs() <= 8, "切歌淡入不得跳变亮度");
        prev = cur;
    }

    let rect = Rect::from_min_size(Pos2::new(10.0, 4.0), Vec2::new(419.0, 140.0));
    let shape = fluid.build_shaded_shell_mesh(rect, 33.0, 1.0, 1.0, 1.25);
    let egui::Shape::Mesh(mesh) = shape else {
        panic!("应生成抗锯齿着色 Mesh");
    };
    assert!(!mesh.vertices.is_empty() && !mesh.indices.is_empty());
    assert!(
        mesh.vertices.iter().any(|v| v.color.a() == 0),
        "外沿须包含 1 物理像素 alpha=0 羽化顶点"
    );

    let notch_rect = Rect::from_min_size(Pos2::new(36.0, 0.0), Vec2::new(420.0, 168.0));
    let notch_shape = fluid.build_shaded_notch_mesh_ex(
        notch_rect,
        crate::ui::notch_shape::NOTCH_EXPANDED_FLARE,
        crate::ui::notch_shape::NOTCH_EXPANDED_FLARE_H,
        crate::ui::notch_shape::NOTCH_EXPANDED_RADIUS,
        1.0,
        1.0,
        1.25,
        true,
    );
    let egui::Shape::Mesh(nmesh) = notch_shape else {
        panic!("刘海流光幻彩应生成着色 Mesh");
    };
    assert!(!nmesh.vertices.is_empty() && !nmesh.indices.is_empty());
    assert!(nmesh
        .vertices
        .iter()
        .all(|v| v.pos.x.is_finite() && v.pos.y.is_finite() && v.pos.y >= notch_rect.top() - 1e-3));
    assert!(
        nmesh
            .vertices
            .iter()
            .any(|v| v.pos.x < notch_rect.left() - crate::ui::notch_shape::NOTCH_EXPANDED_FLARE + 0.5),
        "刘海流光幻彩应覆盖顶部外翻凹肩"
    );
    assert!(nmesh.vertices.iter().any(|v| v.color.a() == 0));
}

#[test]
fn vector_icons_emit_zero_text_shapes() {
    let ctx = egui::Context::default();
    let skin = DesktopSkinPalette::classic_black();
    let raw = egui::RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::splat(256.0))),
        ..Default::default()
    };
    let out = ctx.run(raw, |ctx| {
        let p = ctx.layer_painter(egui::LayerId::background());
        let c = Pos2::new(64.0, 64.0);
        paint_chevron_btn(&p, c, 11.0, 1.0, 0.5, 0.0, &skin, 1.0);
        paint_playback_bars(&p, c, 1.2, true, Color32::WHITE, 1.0);
        paint_play_pause_morph(&p, c, 15.0, 0.0, Color32::WHITE);
        paint_play_pause_morph(&p, c, 15.0, 1.0, Color32::WHITE);
        paint_skip_triangles(&p, c, 1.0, 12.0, Color32::WHITE);
        paint_speaker_icon(&p, c, false, Color32::WHITE, 1.0);
        paint_music_note_icon(&p, c, 20.0, Color32::WHITE);
        paint_stopwatch_icon(&p, c, 15.5, 0.4, Color32::WHITE, 1.0);
        paint_teacup_break(&p, c, 7.2, 1.0, Color32::WHITE, 1.0);
        paint_reset_spin(&p, c, 0.5, Color32::WHITE, 1.0);
        paint_sliders_icon(&p, c, Color32::WHITE, 1.0);
        paint_droplet_icon(&p, c, 12.0, Color32::WHITE);
        paint_chair_icon(&p, c, 0.75, Color32::WHITE);
        paint_tray_icon(&p, c, 28.0, 1.0, Color32::WHITE, Color32::GRAY);
        paint_check_icon(&p, c, 10.0, 1.0, 1.6, Color32::WHITE);
        paint_checklist_icon(&p, c, 32.0, Color32::WHITE, Color32::DARK_GRAY);
        paint_clipboard_icon(&p, c, 22.0, Color32::WHITE, Color32::DARK_GRAY);
        paint_pencil_icon(&p, c, 12.0, Color32::WHITE);
        paint_pin_icon(&p, c, 10.0, Color32::WHITE);
        paint_hold_pin_icon(&p, c, 10.6, 0.0, Color32::WHITE);
        paint_hold_pin_icon(&p, c, 10.6, 1.0, Color32::WHITE);
        paint_weather_illustration(&p, c, 28.0, 0, true, false);
        paint_weather_illustration(&p, c, 28.0, 95, false, true);
        {
            use crate::assist::bluetooth::BtDeviceKind::*;
            for kind in [
                Headphones,
                Earbuds,
                EarbudsStem,
                EarbudsStemTips,
                OpenEar,
                Bone,
                HearingAid,
                Mouse,
                Keyboard,
                Trackpad,
                Pen,
                Presenter,
                Speaker,
                Mic,
                Gamepad,
                JoyCon,
                Watch,
                Band,
                Health,
                Phone,
                Tablet,
                Remote,
                Receiver24G,
                Other,
            ] {
                paint_wireless_device_glyph(&p, c, 12.0, kind, Color32::WHITE);
            }
        }
    });
    assert!(
        !out.shapes
            .iter()
            .any(|cs| matches!(cs.shape, egui::Shape::Text(_))),
        "矢量图标严禁生成 Shape::Text"
    );
}

#[test]
fn custom_theme_pack_domain_colors_respect_palette_and_wcag() {
    use pawkit_core::{PawThemePack, ThemeMode};
    use std::collections::BTreeMap;

    let pack = PawThemePack {
        schema_version: 1,
        id: "amethyst-night".into(),
        name: "紫晶夜色".into(),
        author: "Pawkit".into(),
        version: "1.0.0".into(),
        description: String::new(),
        mode: ThemeMode::Dark,
        paper: "#141020".into(),
        ink: "#F6F2FF".into(),
        accent: "#C084FC".into(),
        primary_button_fill: None,
        glass_alpha: 236,
        uses_backdrop_blur: false,
        is_borderless_black: true,
        overrides: BTreeMap::from([("stage_card".into(), "#1F1930".into())]),
    };
    let skin = DesktopSkinPalette::from_theme_pack(&pack);
    assert_eq!(
        effective_page_preset(DesktopSkinPreset::ClassicBlack, &skin),
        DesktopSkinPreset::MochaNight
    );
    for tab in PawTab::ALL {
        let dom = page_domain_colors(tab, &skin);
        assert_eq!(dom.card_bg, skin.stage_card);
        assert!(wcag_contrast(dom.accent, skin.surface) >= 4.5);
        assert!(wcag_contrast(dom.accent, dom.card_bg) >= 4.5);
        assert!(wcag_contrast(dom.accent_pill_fg, dom.accent_pill_bg) >= 4.5);
    }
    let focus_dom = page_domain_colors(PawTab::Focus, &skin);
    assert_eq!(focus_dom.accent, skin.caramel);
    assert_ne!(focus_dom.accent, focus_break_domain_colors(&skin).accent);
}

#[test]
fn weather_icons_cover_all_wmo_codes_tiers_and_skins_cleanly() {
    const FORBIDDEN_CIRCLE_FILLS: [Color32; 3] = [
        Color32::from_rgb(0xA9, 0x53, 0x25),
        Color32::from_rgb(0xFF, 0xC4, 0x77),
        Color32::from_rgb(0x8D, 0xC8, 0xFF),
    ];
    const CASES: [(u32, bool); 14] = [
        (0, true),
        (0, false),
        (1, true),
        (2, true),
        (2, false),
        (3, true),
        (45, true),
        (51, true),
        (61, true),
        (65, true),
        (71, true),
        (80, true),
        (80, false),
        (95, true),
    ];

    fn verify_shape(shape: &egui::Shape, label: &str, count: &mut usize) {
        match shape {
            egui::Shape::Noop => {}
            egui::Shape::Vec(list) => {
                for s in list {
                    verify_shape(s, label, count);
                }
            }
            egui::Shape::Text(_) => panic!("{label}: 天气图标严禁输出 Shape::Text"),
            egui::Shape::Circle(c) => {
                assert!(
                    !FORBIDDEN_CIRCLE_FILLS.contains(&c.fill),
                    "{label}: 禁止发出与七日预报温标冲突的圆形填充色 {:?}",
                    c.fill
                );
                let b = shape.visual_bounding_rect();
                assert!(
                    b.min.x.is_finite()
                        && b.min.y.is_finite()
                        && b.max.x.is_finite()
                        && b.max.y.is_finite(),
                    "{label}: Circle 边界非有限值 {b:?}"
                );
                *count += 1;
            }
            _ => {
                let b = shape.visual_bounding_rect();
                assert!(
                    b.min.x.is_finite()
                        && b.min.y.is_finite()
                        && b.max.x.is_finite()
                        && b.max.y.is_finite(),
                    "{label}: 图形边界非有限值 {b:?}"
                );
                *count += 1;
            }
        }
    }

    let ctx = egui::Context::default();
    let center = Pos2::new(96.0, 96.0);

    for &(wmo, is_day) in &CASES {
        for &size in &[16.5_f32, 24.0_f32, 50.0_f32] {
            for &is_light in &[false, true] {
                for &time in &[None, Some(1.35_f32)] {
                    let raw = egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::splat(192.0))),
                        ..Default::default()
                    };
                    let out = ctx.run(raw, |ctx| {
                        let p = ctx.layer_painter(egui::LayerId::background());
                        paint_weather_illustration_animated(
                            &p, center, size, wmo, is_day, is_light, time,
                        );
                    });
                    let label = format!(
                        "wmo={wmo} day={is_day} size={size} light={is_light} time={time:?}"
                    );
                    let mut emitted = 0usize;
                    for cs in &out.shapes {
                        verify_shape(&cs.shape, &label, &mut emitted);
                    }
                    assert!(emitted > 0, "{label}: 必须绘制非空几何图元");
                }
            }
        }
    }

    // 额外核对：浅色皮肤弯月保持暮蓝调（严禁偏橙）
    let light_pal = WeatherPalette::resolve(true);
    assert!(
        light_pal.moon_mid.b() > light_pal.moon_mid.r(),
        "浅色皮肤弯月必须为冷暮蓝调，不可偏橙: {:?}",
        light_pal.moon_mid
    );

    // 额外核对：大雾零硬边矩形（非三杠菜单）、雷暴含云体 Mesh + 闪电多边形、阵雨昼夜分化、大雨与小雨分化
    let capture = |wmo: u32, is_day: bool, size: f32| {
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::splat(192.0))),
            ..Default::default()
        };
        ctx.run(raw, |ctx| {
            let p = ctx.layer_painter(egui::LayerId::background());
            paint_weather_illustration(&p, center, size, wmo, is_day, false);
        })
        .shapes
    };
    let fog_shapes = capture(45, true, 50.0);
    assert!(
        !fog_shapes.iter().any(|cs| matches!(cs.shape, egui::Shape::Rect(_))),
        "大雾应使用渐变羽化雾带 Mesh，而非硬边矩形条"
    );
    let thunder_shapes = capture(95, true, 50.0);
    assert!(
        thunder_shapes.iter().any(|cs| matches!(cs.shape, egui::Shape::Mesh(_)))
            && thunder_shapes.iter().any(|cs| matches!(
                &cs.shape,
                egui::Shape::Path(path) if path.closed && path.fill != Color32::TRANSPARENT
            )),
        "雷暴必须同时包含立体雷云与锐利闪电几何"
    );
    let rain_light = capture(61, true, 50.0);
    let rain_heavy = capture(65, true, 50.0);
    assert!(
        rain_heavy.len() > rain_light.len(),
        "大雨 (WMO 65) 应比小雨 (WMO 61) 具备更饱满的雨幕图元"
    );
    let shower_day = capture(80, true, 50.0);
    let shower_night = capture(80, false, 50.0);
    assert_ne!(
        shower_day.len(),
        shower_night.len(),
        "阵雨 (WMO 80) 昼夜表现应随 is_day 切换太阳/弯月"
    );

    // 额外核对：4 瓣积云轮廓围绕枢轴严格单调无自交
    let (contour, _) = build_cumulus_contour(center, 25.0, WeatherTier::Hero);
    let pivot = Pos2::new(center.x, center.y + 25.0 * 0.16);
    let mut prev_angle = None;
    for p in &contour {
        let mut a = (p.y - pivot.y).atan2(p.x - pivot.x);
        if let Some(prev) = prev_angle {
            while a < prev - PI {
                a += TAU;
            }
            assert!(
                a >= prev - 1e-3,
                "积云轮廓围绕内部枢轴必须顺时针单调: prev={prev} cur={a}"
            );
        }
        prev_angle = Some(a);
    }

    // 额外核对：主图标环境氛围光晕在所有天气下输出有限且收敛在半径内的几何体
    for &(wmo, is_day) in &CASES {
        for &is_light in &[false, true] {
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::splat(192.0))),
                ..Default::default()
            };
            let radius = 27.0_f32;
            let out = ctx.run(raw, |ctx| {
                let p = ctx.layer_painter(egui::LayerId::background());
                paint_weather_hero_ambient_halo(&p, center, radius, wmo, is_day, is_light);
            });
            let label = format!("halo wmo={wmo} day={is_day} light={is_light}");
            let mut emitted = 0usize;
            for cs in &out.shapes {
                verify_shape(&cs.shape, &label, &mut emitted);
                let b = cs.shape.visual_bounding_rect();
                assert!(
                    b.min.x >= center.x - radius - 1.0
                        && b.max.x <= center.x + radius + 1.0
                        && b.min.y >= center.y - radius - 1.0
                        && b.max.y <= center.y + radius + 1.0,
                    "{label}: 环境光晕越出预定半径 {radius}: {b:?}"
                );
            }
            assert!(emitted > 0, "{label}: 环境光晕应输出非空图形");
        }
    }
}
