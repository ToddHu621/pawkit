use super::*;
use crate::config::PawPreset;

fn visit_shapes(shape: &egui::Shape, f: &mut impl FnMut(&egui::Shape)) {
    match shape {
        egui::Shape::Noop => {}
        egui::Shape::Vec(list) => {
            for item in list {
                visit_shapes(item, f);
            }
        }
        other => f(other),
    }
}

#[test]
fn paw_cushion_presets_paint_same_hue_soft_edge_without_dark_outer_stroke() {
    let ctx = egui::Context::default();
    let center = Pos2::new(64.0, 64.0);
    let size = 40.0_f32;
    let sphere_r = 17.0_f32 * (size / 40.0);
    let swatch_size = 29.0_f32;
    let swatch_r = 17.0_f32 * (swatch_size / 40.0);

    for preset in [
        PawPreset::SageGreen,
        PawPreset::CreamWhite,
        PawPreset::WarmApricot,
        PawPreset::HazeBlue,
        PawPreset::BeanPastePink,
    ] {
        let style = PawCushionStyle::from_preset(preset, preset.base_color());
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::splat(128.0))),
            ..Default::default()
        };
        let out = ctx.run(raw, |ctx| {
            let painter = ctx.layer_painter(egui::LayerId::background());
            paint_treasure_bag_cushion(
                &painter,
                center,
                size,
                &style,
                0.0,
                false,
                1.0,
                PawBagIcon::Paw,
                false,
            );
        });

        let base_dom = [style.base.r(), style.base.g(), style.base.b()]
            .iter()
            .enumerate()
            .max_by_key(|(_, &v)| v)
            .map(|(i, _)| i);

        let mut mesh_count = 0usize;
        let mut ellipse_count = 0usize;
        let mut rim_count = 0usize;
        let mut glint_segments = 0usize;
        for cs in &out.shapes {
            visit_shapes(&cs.shape, &mut |shape| match shape {
                egui::Shape::Circle(c) => {
                    if c.fill.a() > 0 {
                        assert!(
                            c.fill.r() <= c.fill.a()
                                && c.fill.g() <= c.fill.a()
                                && c.fill.b() <= c.fill.a(),
                            "{preset:?} 球面圆形填充应使用线性预乘色: {:?}",
                            c.fill
                        );
                    }
                    if c.stroke.width > 0.0 && c.stroke.color.a() > 0 {
                        let col = c.stroke.color;
                        assert!(
                            col.r() <= col.a() && col.g() <= col.a() && col.b() <= col.a(),
                            "{preset:?} 外圈描边应使用线性预乘色: {col:?}"
                        );
                        if (c.radius - sphere_r).abs() < 0.5 {
                            rim_count += 1;
                            assert!(
                                col.a() < 210,
                                "{preset:?} 外缘轮廓不得使用生硬不透明深黑描边: {col:?}"
                            );
                            let af = col.a() as f32 / 255.0;
                            let max_unpremul =
                                (col.r().max(col.g()).max(col.b()) as f32 / af).round();
                            assert!(
                                max_unpremul >= 85.0,
                                "{preset:?} 外缘轮廓不得退化为重黑描边: {col:?}"
                            );
                            let rim_dom = [col.r(), col.g(), col.b()]
                                .iter()
                                .enumerate()
                                .max_by_key(|(_, &v)| v)
                                .map(|(i, _)| i);
                            assert_eq!(
                                rim_dom, base_dom,
                                "{preset:?} 外缘细轮廓应与本色保持同色相: {col:?}"
                            );
                        }
                    }
                }
                egui::Shape::Mesh(m) => {
                    mesh_count += 1;
                    assert!(
                        m.vertices.len() > 64 * 7,
                        "{preset:?} 球面网格细分度与羽化裙边不足: {}",
                        m.vertices.len()
                    );
                    let outer_ring = &m.vertices[m.vertices.len() - 64..];
                    assert!(
                        outer_ring.iter().all(|v| v.color == Color32::TRANSPARENT),
                        "{preset:?} 球面网格最外环必须为全透明 AA 羽化裙边（杜绝 12/6 点毛刺）"
                    );
                    assert!(
                        outer_ring
                            .iter()
                            .all(|v| (v.pos - center).length() > sphere_r + 0.1),
                        "{preset:?} 球面羽化裙边半径应位于 sphere_r 外侧"
                    );
                    assert!(
                        m.vertices
                            .iter()
                            .all(|v| v.pos.x.is_finite() && v.pos.y.is_finite()),
                        "{preset:?} 球面网格包含非有限坐标"
                    );
                    assert!(
                        m.vertices.iter().all(|v| {
                            v.color.r() <= v.color.a()
                                && v.color.g() <= v.color.a()
                                && v.color.b() <= v.color.a()
                        }),
                        "{preset:?} 球面网格顶点色应全部满足线性预乘约束"
                    );
                }
                egui::Shape::Ellipse(_) => {
                    ellipse_count += 1;
                }
                egui::Shape::LineSegment { stroke, .. } if stroke.color.a() > 0 => {
                    glint_segments += 1;
                    let col = stroke.color;
                    assert!(
                        col.r() <= col.a() && col.g() <= col.a() && col.b() <= col.a(),
                        "{preset:?} 左上微光弧应满足线性预乘约束: {col:?}"
                    );
                }
                _ => {}
            });
        }

        assert_eq!(mesh_count, 1, "{preset:?} 应输出 1 枚同色球面 Mesh");
        assert_eq!(rim_count, 1, "{preset:?} 应输出 1 圈克制同色细轮廓");
        assert_eq!(ellipse_count, 0, "{preset:?} 球体下方不应绘制多余接地椭圆阴影");
        assert_eq!(glint_segments, 16, "{preset:?} 应输出 16 段左上微光弧线");

        // 设置页 29px 选中色卡（is_open = true）绝不得在 r + 0.5 之外画出多余外圈光环
        let swatch_raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::splat(128.0))),
            ..Default::default()
        };
        let swatch_out = ctx.run(swatch_raw, |ctx| {
            let painter = ctx.layer_painter(egui::LayerId::background());
            paint_treasure_bag_cushion(
                &painter,
                center,
                swatch_size,
                &style,
                0.0,
                true,
                1.0,
                PawBagIcon::Paw,
                false,
            );
        });
        for cs in &swatch_out.shapes {
            visit_shapes(&cs.shape, &mut |shape| {
                if let egui::Shape::Circle(c) = shape {
                    let stray_outer_halo = c.stroke.width > 0.0
                        && c.stroke.color.a() > 0
                        && c.radius > swatch_r + 0.5;
                    assert!(
                        !stray_outer_halo,
                        "{preset:?} 29px 设置色卡选中态不得在球体外侧绘制多余光环: {c:?}"
                    );
                }
            });
        }
    }
}

#[test]
fn qq_wecom_feishu_icons_strip_white_card_and_preserve_enclosed_white() {
    let ctx = egui::Context::default();
    let bounds = Rect::from_min_size(Pos2::ZERO, Vec2::new(160.0, 48.0));
    let targets = [PawBagIcon::Qq, PawBagIcon::WeCom, PawBagIcon::Feishu];
    let out = ctx.run(
        egui::RawInput {
            screen_rect: Some(bounds),
            ..Default::default()
        },
        |ctx| {
            let painter = ctx.layer_painter(egui::LayerId::background());
            for (i, icon) in targets.into_iter().enumerate() {
                paint_semantic_event_badge(
                    &painter,
                    Pos2::new(24.0 + i as f32 * 44.0, 24.0),
                    11.0,
                    icon,
                    1.0,
                    false,
                );
            }
        },
    );
    for (icon, key) in [
        (PawBagIcon::Qq, "peeko-qq-client-icon"),
        (PawBagIcon::WeCom, "peeko-wecom-client-icon"),
        (PawBagIcon::Feishu, "peeko-feishu-client-icon"),
    ] {
        let tex = ctx
            .data(|d| d.get_temp::<egui::TextureHandle>(egui::Id::new(key)))
            .expect("brand texture must be cached");
        let (_, delta) = out
            .textures_delta
            .set
            .iter()
            .find(|(id, _)| *id == tex.id())
            .expect("brand texture upload delta must exist");
        let egui::ImageData::Color(img) = &delta.image else {
            panic!("expected color texture for {icon:?}");
        };
        assert_eq!(img.size, [128, 128]);
        // 四角必须完全透明（零白底圆角框）
        for (cx, cy) in [(0, 0), (127, 0), (0, 127), (127, 127), (6, 6), (121, 6)] {
            assert_eq!(
                img.pixels[cy * 128 + cx].a(),
                0,
                "{icon:?} corner ({cx},{cy}) must be transparent without white background card"
            );
        }
        // 必须保留高饱和不透明品牌色像素
        assert!(
            img.pixels
                .iter()
                .any(|c| c.a() == 255 && (c.r() != c.g() || c.g() != c.b())),
            "{icon:?} must retain opaque chromatic pixels"
        );
        // QQ 企鹅内部白色肚皮与双眸必须保持 100% 不透明纯白
        if icon == PawBagIcon::Qq {
            let opaque_white = img
                .pixels
                .iter()
                .filter(|c| c.a() == 255 && c.r() >= 245 && c.g() >= 245 && c.b() >= 245)
                .count();
            assert!(
                opaque_white >= 800,
                "QQ penguin enclosed white belly & eyes must stay opaque white, got {opaque_white}"
            );
        }
    }
}
