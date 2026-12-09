mod skin_tests {
    use crate::config::DesktopSkinPreset;
    use crate::ui::theme::{
        begin_glass_blur_frame, build_live_liquid_glass_shell_shapes, is_custom_theme_active,
        mix_rgb, relative_luminance, resolve_effective_desktop_skin, set_custom_theme_override,
        set_live_glass_blur, take_glass_blur_pieces, wcag_contrast, DesktopSkinPalette,
        PawBagIcon, SettingsPalette,
    };
    use eframe::egui::{self, Color32, Pos2, Rect, Vec2};

    #[test]
    fn all_desktop_skins_meet_wcag_contrast_and_follow_daylight_shifts() {
        assert_eq!(DesktopSkinPreset::ALL.len(), 8);
        for preset in DesktopSkinPreset::ALL {
            for (min_of_day, sys_dark) in [
                (8 * 60, false),
                (12 * 60, false),
                (18 * 60, false),
                (23 * 60, true),
            ] {
                let pal = DesktopSkinPalette::resolve(preset, min_of_day, sys_dark);
                assert!(
                    wcag_contrast(pal.text_primary, pal.surface) >= 7.0,
                    "{:?} text_primary 对比度不足",
                    preset
                );
                let effective_glass_a = (f32::from(pal.surface_glass.a()) / 255.0).max(162.0 / 255.0);
                let over_dark_wallpaper = mix_rgb(Color32::BLACK, pal.surface, effective_glass_a);
                for background in [pal.surface, pal.stage_card, pal.segmented_well, pal.selected_pill] {
                    for ink in [
                        pal.text_secondary,
                        pal.text_muted,
                        pal.caramel,
                        pal.sage,
                        pal.sapphire,
                        pal.coral,
                    ] {
                        assert!(
                            wcag_contrast(ink, background) >= 4.5,
                            "{preset:?} {ink:?} 在 {background:?} 上的对比度不足"
                        );
                    }
                }
                assert!(
                    wcag_contrast(pal.on_accent, pal.caramel) >= 4.5,
                    "{:?} on_accent 对比度不足",
                    preset
                );
                for backdrop in [
                    pal.bubble_surface,
                    pal.selection_fill,
                    pal.selected_pill,
                    over_dark_wallpaper,
                ] {
                    assert!(
                        wcag_contrast(pal.text_primary, backdrop) >= 7.0,
                        "{preset:?} 文字 {backdrop:?}"
                    );
                    assert!(
                        wcag_contrast(pal.text_muted, backdrop) >= 4.5,
                        "{preset:?} 辅助文字 {backdrop:?}"
                    );
                    assert!(
                        wcag_contrast(pal.caramel, backdrop) >= 4.5,
                        "{preset:?} 强调色 {backdrop:?}"
                    );
                }
                assert_eq!(pal.bubble_surface.a(), 255, "{preset:?} 气泡底色须稳定");
                for accent in [pal.caramel, pal.sapphire, pal.sage] {
                    let (button, glyph) = pal.primary_action_colors(accent);
                    assert_eq!(button.a(), 255);
                    assert!(
                        wcag_contrast(glyph, button) >= 4.5,
                        "{preset:?} 主按钮文字对比度不足: {glyph:?} over {button:?}"
                    );
                }
            }
        }
        let morning = DesktopSkinPalette::resolve(DesktopSkinPreset::FollowDaylight, 8 * 60, false);
        let day = DesktopSkinPalette::resolve(DesktopSkinPreset::FollowDaylight, 12 * 60, false);
        let dusk = DesktopSkinPalette::resolve(DesktopSkinPreset::FollowDaylight, 18 * 60 + 15, false);
        let night = DesktopSkinPalette::resolve(DesktopSkinPreset::FollowDaylight, 22 * 60, false);
        let sys_dark = DesktopSkinPalette::resolve(DesktopSkinPreset::FollowDaylight, 12 * 60, true);
        assert_eq!(morning, DesktopSkinPalette::mist_mica());
        assert_eq!(day, DesktopSkinPalette::warm_porcelain());
        assert!(!dusk.is_dark && dusk.is_dusk);
        assert!(night.is_dark);
        assert_eq!(night, DesktopSkinPalette::classic_black());
        assert_eq!(sys_dark, DesktopSkinPalette::classic_black());
    }

    #[test]
    fn default_skin_opacities_blur_off_and_luma_adapt_on_match_spec() {
        let defaults = crate::config::Settings::default();
        assert!(defaults.backdrop_luma_adapt, "毛玻璃亮度自适应必须默认打开");
        assert_eq!(defaults.desktop_skin_blur_override, None);
        assert_eq!(defaults.desktop_skin_opacity_pct, None);

        // 第 1(极夜纯黑)、2(奶油暖白)、6(初樱柔粉) 初始背景不透明度为 100% (alpha=255)
        for solid in [
            DesktopSkinPreset::ClassicBlack,
            DesktopSkinPreset::WarmPorcelain,
            DesktopSkinPreset::SakuraMist,
        ] {
            let pal = DesktopSkinPalette::resolve(solid, 12 * 60, false);
            assert_eq!(pal.surface_glass.a(), 255, "{solid:?} 初始不透明度应为 100%");
            assert!(!pal.uses_backdrop_blur, "{solid:?} 背景模糊应默认关闭");
        }

        // 第 3(晴雪磨砂)、4(深空磨砂)、5(流光幻彩)、7(液态玻璃) 初始背景不透明度为最低 45% (alpha=115)
        for translucent in [
            DesktopSkinPreset::MistMica,
            DesktopSkinPreset::MochaNight,
            DesktopSkinPreset::FluidCloud,
            DesktopSkinPreset::LiquidGlass,
        ] {
            let pal = DesktopSkinPalette::resolve(translucent, 12 * 60, false);
            assert_eq!(pal.surface_glass.a(), 115, "{translucent:?} 初始不透明度应为最低 45%");
            assert!(!pal.uses_backdrop_blur, "{translucent:?} 背景模糊应默认关闭");
        }

        // 全部 8 款内置皮肤默认均关闭背景模糊
        for preset in DesktopSkinPreset::ALL {
            for (m, sys_dark) in [(8 * 60, false), (12 * 60, false), (22 * 60, true)] {
                let pal = DesktopSkinPalette::resolve(preset, m, sys_dark);
                assert!(!pal.uses_backdrop_blur, "{preset:?} 在 ({m}, {sys_dark}) 下应默认关闭背景模糊");
            }
        }

        // 关闭背景模糊时，45% 半透皮肤应忠实按 45% (alpha=115) 绘制，不得被 fallback 拉回实底
        let ctx = egui::Context::default();
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(320.0, 140.0));
        set_live_glass_blur(&ctx, true);
        for translucent in [
            DesktopSkinPalette::mist_mica(),
            DesktopSkinPalette::mocha_night(),
            DesktopSkinPalette::liquid_glass(),
        ] {
            begin_glass_blur_frame(&ctx);
            let shapes = build_live_liquid_glass_shell_shapes(&ctx, rect, 18.0, &translucent, 1.0, 1.0);
            let egui::Shape::Rect(base) = &shapes[0] else {
                panic!("首层应为圆角矩形底色");
            };
            assert_eq!(base.fill.a(), 115, "关闭模糊时半透皮肤应保持默认 45% 透明度");
            assert!(take_glass_blur_pieces(&ctx).is_empty(), "关闭模糊时不得登记 DWM 模糊区域");
        }
    }

    #[test]
    fn classic_black_and_fluid_cloud_have_zero_outer_stroke_and_expected_blur() {
        let classic = DesktopSkinPalette::classic_black();
        assert!(classic.is_borderless_black && classic.is_dark && !classic.uses_backdrop_blur);
        assert_eq!(classic.surface, Color32::BLACK);
        assert_eq!(classic.outer_border, Color32::TRANSPARENT);
        assert_eq!(classic.inner_rim, Color32::TRANSPARENT);

        let fluid = DesktopSkinPalette::fluid_cloud();
        assert!(fluid.is_fluid_cloud && fluid.is_dark && !fluid.uses_backdrop_blur);
        assert_eq!(fluid.surface_glass.a(), 115);
        assert_eq!(fluid.outer_border, Color32::TRANSPARENT);
        assert_eq!(fluid.inner_rim, Color32::TRANSPARENT);
        for neutral in [
            fluid.segmented_well,
            fluid.surface,
            fluid.stage_card_soft,
            fluid.stage_card,
            fluid.surface_elevated,
            fluid.selected_pill,
            fluid.neutral_chip,
            fluid.neutral_chip_hover,
        ] {
            let mx = neutral.r().max(neutral.g()).max(neutral.b());
            let mn = neutral.r().min(neutral.g()).min(neutral.b());
            assert!(mx - mn <= 8, "流彩云境中性底阶色偏须 <= 8: {neutral:?}");
        }

        let ctx = egui::Context::default();
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(419.0, 140.0));
        set_live_glass_blur(&ctx, true);

        begin_glass_blur_frame(&ctx);
        let classic_shapes = build_live_liquid_glass_shell_shapes(&ctx, rect, 33.0, &classic, 1.0, 1.0);
        assert_eq!(classic_shapes.len(), 1, "无界纯黑不得生成外圈描边");
        assert!(take_glass_blur_pieces(&ctx).is_empty(), "纯黑皮肤不得触发 DWM 模糊登记");

        // 手动开启背景模糊后，流彩云境应正常登记 Win11 实时毛玻璃模糊区域
        let mut fluid_blurred = fluid;
        fluid_blurred.apply_user_surface_overrides(None, Some(true));
        begin_glass_blur_frame(&ctx);
        let fluid_shapes = build_live_liquid_glass_shell_shapes(&ctx, rect, 33.0, &fluid_blurred, 1.0, 1.0);
        assert_eq!(fluid_shapes.len(), 1, "流彩云境不得生成外圈描边");
        assert_eq!(take_glass_blur_pieces(&ctx).len(), 1, "开启模糊后流彩云境应登记 Win11 实时毛玻璃模糊区域");
    }

    #[test]
    fn mocha_night_and_sakura_mist_keep_elevation_and_contrast() {
        let graphite = DesktopSkinPalette::mocha_night();
        assert!(
            graphite.caramel.b() > graphite.caramel.r() + 80,
            "夜幕暗璃强调色须为清冷晴空蓝而非橘色: {:?}",
            graphite.caramel
        );
        let dark_layers = [
            graphite.segmented_well,
            graphite.surface,
            graphite.stage_card,
            graphite.surface_elevated,
            graphite.selected_pill,
        ];
        assert!(
            dark_layers
                .windows(2)
                .all(|pair| relative_luminance(pair[0]) < relative_luminance(pair[1])),
            "MochaNight 凹槽 -> 主底 -> 卡片 -> 浮层 -> 选中胶囊须呈严格递增亮度阶梯: {dark_layers:?}"
        );
        let classic = DesktopSkinPalette::classic_black();
        let classic_layers = [
            classic.surface,
            classic.segmented_well,
            classic.stage_card,
            classic.surface_elevated,
            classic.selected_pill,
        ];
        assert!(
            classic_layers
                .windows(2)
                .all(|pair| relative_luminance(pair[0]) < relative_luminance(pair[1])),
            "ClassicBlack 纯黑主底 -> 凹槽 -> 卡片 -> 浮层 -> 选中胶囊须呈严格递增亮度阶梯: {classic_layers:?}"
        );

        let sakura = DesktopSkinPalette::sakura_mist();
        assert!(
            !sakura.is_dark
                && !sakura.is_dusk
                && !sakura.is_coastal
                && !sakura.is_frosted
                && !sakura.is_borderless_black
                && !sakura.is_fluid_cloud
                && !sakura.uses_backdrop_blur
        );
        assert_eq!(sakura.surface, Color32::from_rgb(0xFD, 0xF2, 0xF5));
        assert_ne!(sakura.surface, DesktopSkinPalette::warm_porcelain().surface);
        assert_ne!(sakura.surface, DesktopSkinPalette::mist_mica().surface);
        assert!(
            sakura.caramel.r() > sakura.caramel.g() + 80 && sakura.caramel.b() > sakura.caramel.g(),
            "绯樱轻雾强调色须为清雅绯梅玫瑰红: {:?}",
            sakura.caramel
        );
        assert!(wcag_contrast(sakura.text_primary, sakura.surface) >= 12.0);
        assert!(wcag_contrast(sakura.text_primary, sakura.stage_card) >= 7.0);
        assert!(wcag_contrast(sakura.text_secondary, sakura.surface) >= 4.5);
        assert!(wcag_contrast(sakura.text_secondary, sakura.stage_card) >= 4.5);
        assert!(wcag_contrast(sakura.text_muted, sakura.surface) >= 4.5);
        assert!(wcag_contrast(sakura.text_muted, sakura.stage_card) >= 4.5);
        assert!(wcag_contrast(sakura.caramel, sakura.surface) >= 4.5);
        assert!(wcag_contrast(sakura.caramel, sakura.selected_pill) >= 4.5);
        assert!(wcag_contrast(Color32::WHITE, sakura.primary_button_fill) >= 4.5);
        assert!(
            relative_luminance(sakura.selected_pill) > relative_luminance(sakura.segmented_well),
            "绯樱轻雾选中胶囊须浮于凹槽之上"
        );
        assert!(
            sakura.selected_pill_border.a() > 0,
            "绯樱轻雾选中胶囊须具备清晰非透明边框"
        );

        for (name, skin) in [
            ("ClassicBlack", classic),
            ("MochaNight", graphite),
            ("SakuraMist", sakura),
        ] {
            let (cta_fill, cta_ink) = skin.primary_action_colors(skin.caramel);
            assert!(wcag_contrast(cta_ink, cta_fill) >= 4.5, "{name} CTA 对比度不足");
            assert!(wcag_contrast(skin.text_secondary, skin.rail_track) >= 3.0);
            assert!(wcag_contrast(skin.caramel, skin.rail_track) >= 3.0);
            assert_ne!(skin.reminder_accent(PawBagIcon::Water), skin.text_primary);
            assert_ne!(skin.reminder_accent(PawBagIcon::Sedentary), skin.text_primary);
            assert!(wcag_contrast(skin.reminder_accent(PawBagIcon::Water), skin.surface) >= 4.5);
        }
    }

    #[test]
    fn dark_and_frosted_shells_support_live_acrylic_and_crisp_fallback() {
        for mut skin in [
            DesktopSkinPalette::mocha_night(),
            DesktopSkinPalette::mist_mica(),
        ] {
            assert_ne!(skin.surface, Color32::BLACK);
            assert_eq!(skin.surface_glass.a(), 115);
            assert!(!skin.uses_backdrop_blur);
            skin.apply_user_surface_overrides(None, Some(true));

            let ctx = egui::Context::default();
            let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(330.0, 170.0));
            set_live_glass_blur(&ctx, true);
            let blur_shapes = build_live_liquid_glass_shell_shapes(&ctx, rect, 18.0, &skin, 1.0, 1.0);
            assert_eq!(blur_shapes.len(), 2, "外壳仅含纯净底色与单层清晰描边，杜绝双圈描边与未羽化网格噪点");
            assert!(
                !blur_shapes.iter().any(|s| matches!(s, egui::Shape::Mesh(_))),
                "外壳不得叠加未羽化顶点渐变网格"
            );
            assert_eq!(take_glass_blur_pieces(&ctx).len(), 1);

            set_live_glass_blur(&ctx, false);
            let solid_shapes = build_live_liquid_glass_shell_shapes(&ctx, rect, 18.0, &skin, 1.0, 1.0);
            let egui::Shape::Rect(base) = &solid_shapes[0] else {
                panic!("首层应为圆角矩形底色");
            };
            assert!(base.fill.a() >= 245, "开启模糊但在无模糊回退环境应自动收实底色保证文字锐利");
            let _ = take_glass_blur_pieces(&ctx);
        }

        // iOS 26 液态玻璃紧凑胶囊：均匀水晶透底 + 极淡暗色外分界 + 非对称菲涅尔折光边（左上强、右下柔、两侧极轻），
        // 杜绝粗白分割外圈与上下双色填充断层；并验证动态光标追光与 0% 静息收敛。
        let mut lg = DesktopSkinPalette::liquid_glass();
        assert_eq!(lg.surface_glass.a(), 115);
        assert!(!lg.uses_backdrop_blur);
        lg.apply_user_surface_overrides(None, Some(true));
        let ctx = egui::Context::default();
        let cap_rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(260.0, 33.0));
        set_live_glass_blur(&ctx, true);
        let lg_cap_shapes = build_live_liquid_glass_shell_shapes(&ctx, cap_rect, 16.5, &lg, 1.0, 1.0);
        assert_eq!(
            lg_cap_shapes.len(),
            3,
            "iOS 26 液态玻璃静止胶囊应含均匀水晶透底 + 极淡对比分隔线 + 非对称菲涅尔折光边（零上下分层填充）"
        );
        let egui::Shape::Rect(sep_shape) = &lg_cap_shapes[1] else {
            panic!("第二层应为极淡外缘暗色对比分隔线");
        };
        assert!(
            sep_shape.stroke.color.a() <= 28,
            "外缘对比分隔线应极度克制，绝不形成粗边框: alpha={}",
            sep_shape.stroke.color.a()
        );
        let egui::Shape::Mesh(rim_mesh) = &lg_cap_shapes[2] else {
            panic!("第三层应为非对称菲涅尔折光边 Mesh");
        };
        assert!(
            rim_mesh.vertices.iter().any(|v| v.color.a() == 0),
            "菲涅尔折光边内侧必须平滑羽化至 alpha=0"
        );
        let top_left_alpha = rim_mesh
            .vertices
            .iter()
            .filter(|v| v.pos.x < 24.0 && v.pos.y < 12.0 && v.color.a() > 0)
            .map(|v| v.color.a())
            .max()
            .unwrap_or(0);
        let side_alpha = rim_mesh
            .vertices
            .iter()
            .filter(|v| v.pos.x > 256.0 && (v.pos.y - 16.5).abs() < 4.0 && v.color.a() > 0)
            .map(|v| v.color.a())
            .min()
            .unwrap_or(255);
        assert!(
            top_left_alpha > side_alpha + 40,
            "iOS 26 非对称菲涅尔折光边应呈现左上高光强于侧边: top_left={top_left_alpha} side={side_alpha}"
        );
        assert_eq!(take_glass_blur_pieces(&ctx).len(), 1);

        // 悬停在展开面板上时不得产生大面积亮白光标光斑（图元数量与静止态完全一致）
        let panel_rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(420.0, 220.0));
        let idle_panel_shapes = build_live_liquid_glass_shell_shapes(&ctx, panel_rect, 22.0, &lg, 1.0, 1.0);
        let hover_panel_shapes = crate::ui::theme::build_live_liquid_glass_shell_shapes_with_light(
            &ctx,
            panel_rect,
            22.0,
            &lg,
            1.0,
            1.0,
            crate::ui::theme::LiquidGlassLightState {
                cursor_world: Pos2::new(300.0, 95.0),
                presence: 1.0,
                press: 0.0,
                shine_t: 1.0,
            },
        );
        assert_eq!(
            hover_panel_shapes.len(),
            idle_panel_shapes.len(),
            "液态玻璃悬停时不应额外叠加刺眼光标焦散圆斑"
        );
        let _ = take_glass_blur_pieces(&ctx);

        // 动态光标追光 + 离开后收敛至 0% CPU 静息
        let (active_light, moving) = crate::ui::theme::step_liquid_glass_dynamics(
            &ctx,
            "unit_test_cap",
            cap_rect,
            Some(Pos2::new(130.0, 16.0)),
            false,
            true,
            false,
        );
        assert!(moving, "指针首次移入或触发流光时应请求动效帧");
        assert!(active_light.shine_t < 1.0);
        let mut settled = false;
        for _ in 0..160 {
            let (_, anim) = crate::ui::theme::step_liquid_glass_dynamics(
                &ctx,
                "unit_test_cap",
                cap_rect,
                None,
                false,
                false,
                false,
            );
            if !anim {
                settled = true;
                break;
            }
        }
        assert!(settled, "指针离开且流光结束后，液态玻璃动态光学状态必须收敛至静止 0% CPU");
    }

    #[test]
    fn settings_palette_2_0_meets_wcag_contrast_and_dual_track_elevation() {
        for pal in [SettingsPalette::cream_light(), SettingsPalette::mocha_dark()] {
            assert!(
                wcag_contrast(pal.text, pal.card_bg) >= 11.0,
                "dark={} 设置正文对比度不足",
                pal.dark
            );
            assert!(
                wcag_contrast(pal.muted, pal.card_bg) >= 5.5,
                "dark={} 设置次要说明对比度不足",
                pal.dark
            );
            assert!(
                wcag_contrast(Color32::WHITE, pal.accent_fill) >= 4.5,
                "dark={} 实心主按钮白字对比度须 >= 4.5",
                pal.dark
            );
            assert!(
                wcag_contrast(pal.caramel, pal.card_bg) >= 4.2,
                "dark={} 强调色文字对比度不足",
                pal.dark
            );
            assert!(
                wcag_contrast(pal.caramel, pal.selected_pill) >= 4.5,
                "dark={} 强调色在选中胶囊底色上对比度须 >= 4.5",
                pal.dark
            );
            assert!(
                pal.caramel.g() > pal.caramel.r() && pal.caramel.g() > pal.caramel.b(),
                "dark={} 主强调色应保持暖瓷松柏绿主色相: {:?}",
                pal.dark,
                pal.caramel
            );
        }
        let light = SettingsPalette::cream_light();
        assert!(
            wcag_contrast(light.caramel, light.card_bg) >= 5.3,
            "浅色松绿强调色对比度须 >= 5.3"
        );
        assert!(
            wcag_contrast(Color32::WHITE, light.accent_fill) >= 4.9,
            "浅色松绿实心按钮白字对比度须 >= 4.9"
        );
        let dark = SettingsPalette::mocha_dark();
        assert!(
            wcag_contrast(dark.caramel, dark.card_bg) >= 8.5,
            "深色柔松绿强调色对比度须 >= 8.5"
        );
        assert!(
            wcag_contrast(Color32::WHITE, dark.accent_fill) >= 5.0,
            "深色实心主按钮白字对比度须 >= 5.0"
        );
        assert!(
            dark.sidebar_bg.r() < dark.canvas_bg.r()
                && dark.canvas_bg.r() < dark.card_bg.r()
                && dark.card_bg.r() < dark.selected_pill.r(),
            "曜石深色设置面板须保持 侧栏 -> 画布 -> 卡片 -> 选中胶囊 递增高度感"
        );
    }

    #[test]
    fn from_theme_pack_derives_light_and_dark_palettes_with_overrides_and_flags() {
        use pawkit_core::{PawThemePack, ThemeMode};
        use std::collections::BTreeMap;

        let light_pack = PawThemePack {
            schema_version: 1,
            id: "matcha-cream".into(),
            name: "抹茶奶油".into(),
            author: "Pawkit".into(),
            version: "1.0.0".into(),
            description: "清透抹茶浅色包".into(),
            mode: ThemeMode::Light,
            paper: "#F6FAF4".into(),
            ink: "#1E2B20".into(),
            accent: "#2D7A4F".into(),
            primary_button_fill: Some("#21633E".into()),
            glass_alpha: 232,
            uses_backdrop_blur: true,
            is_borderless_black: false,
            overrides: BTreeMap::from([
                ("stage_card".into(), "#EEF5EB".into()),
                ("stage_border".into(), "#D5E3D0CC".into()),
                ("bubble_surface".into(), "#FBFEF9DD".into()),
                ("selected_pill".into(), "#FFFFFF".into()),
                ("segmented_well".into(), "#E6EFE2".into()),
            ]),
        };
        let light = DesktopSkinPalette::from_theme_pack(&light_pack);
        assert!(!light.is_dark);
        assert!(light.uses_backdrop_blur);
        assert!(!light.is_borderless_black);
        assert_eq!(light.surface, Color32::from_rgb(0xF6, 0xFA, 0xF4));
        assert_eq!(light.surface_glass.a(), 232);
        assert_eq!(light.stage_card, Color32::from_rgb(0xEE, 0xF5, 0xEB));
        assert_eq!(light.stage_border.a(), 255);
        assert_eq!(light.bubble_surface.a(), 255);
        assert_eq!(light.selected_pill, Color32::WHITE);
        assert_eq!(light.segmented_well, Color32::from_rgb(0xE6, 0xEF, 0xE2));
        assert!(wcag_contrast(light.text_primary, light.surface) >= 7.0);
        assert!(wcag_contrast(light.text_primary, light.stage_card) >= 7.0);
        for ink in [
            light.text_secondary,
            light.text_muted,
            light.caramel,
            light.sapphire,
            light.sage,
            light.coral,
        ] {
            assert!(wcag_contrast(ink, light.surface) >= 4.5);
            assert!(wcag_contrast(ink, light.stage_card) >= 4.5);
        }
        assert!(wcag_contrast(light.on_accent, light.caramel) >= 4.5);
        assert!(wcag_contrast(light.on_accent, light.primary_button_fill) >= 4.5);

        let dark_pack = PawThemePack {
            schema_version: 1,
            id: "midnight-plum".into(),
            name: "午夜梅墨".into(),
            author: "Pawkit".into(),
            version: "1.0.0".into(),
            description: "深邃暗色包".into(),
            mode: ThemeMode::Dark,
            paper: "#14121B".into(),
            ink: "#F4F0FA".into(),
            accent: "#B78BFA".into(),
            primary_button_fill: Some("#2A1B4E".into()),
            glass_alpha: 240,
            uses_backdrop_blur: false,
            is_borderless_black: true,
            overrides: BTreeMap::from([
                ("stage_card".into(), "#1E1A28".into()),
                ("bubble_border".into(), "#38304A".into()),
            ]),
        };
        let dark = DesktopSkinPalette::from_theme_pack(&dark_pack);
        assert!(dark.is_dark);
        assert!(dark.is_borderless_black);
        assert!(!dark.uses_backdrop_blur);
        assert_eq!(dark.outer_border, Color32::TRANSPARENT);
        assert_eq!(dark.inner_rim, Color32::TRANSPARENT);
        assert_eq!(dark.surface, Color32::from_rgb(0x14, 0x12, 0x1B));
        assert_eq!(dark.stage_card, Color32::from_rgb(0x1E, 0x1A, 0x28));
        assert_eq!(dark.surface_glass.a(), 240);
        assert_eq!(dark.bubble_surface.a(), 255);
        assert_eq!(dark.stage_border.a(), 255);
        assert!(wcag_contrast(dark.text_primary, dark.surface) >= 7.0);
        assert!(wcag_contrast(dark.text_primary, dark.stage_card) >= 7.0);
        for ink in [
            dark.text_secondary,
            dark.text_muted,
            dark.caramel,
            dark.sapphire,
            dark.sage,
            dark.coral,
        ] {
            assert!(wcag_contrast(ink, dark.surface) >= 4.5);
            assert!(wcag_contrast(ink, dark.stage_card) >= 4.5);
        }
        assert!(wcag_contrast(dark.on_accent, dark.caramel) >= 4.5);
        assert!(wcag_contrast(dark.on_accent, dark.primary_button_fill) >= 4.5);
    }

    #[test]
    fn from_theme_pack_wcag_guardrails_auto_fix_low_contrast_overrides_and_context_override() {
        use pawkit_core::{PawThemePack, ThemeMode};
        use std::collections::BTreeMap;

        for (mode, paper, bad_ink) in [
            (ThemeMode::Dark, "#121418", "#191B20"),
            (ThemeMode::Light, "#FAF8F5", "#F1EFEA"),
        ] {
            let hostile_pack = PawThemePack {
                schema_version: 1,
                id: "low-contrast-probe".into(),
                name: "低对比测试".into(),
                author: "Test".into(),
                version: "1.0.0".into(),
                description: String::new(),
                mode,
                paper: paper.into(),
                ink: bad_ink.into(),
                accent: bad_ink.into(),
                primary_button_fill: Some(bad_ink.into()),
                glass_alpha: 224,
                uses_backdrop_blur: false,
                is_borderless_black: false,
                overrides: BTreeMap::from([
                    ("text_primary".into(), bad_ink.into()),
                    ("text_secondary".into(), bad_ink.into()),
                    ("text_muted".into(), bad_ink.into()),
                    ("caramel".into(), bad_ink.into()),
                    ("sapphire".into(), bad_ink.into()),
                    ("sage".into(), bad_ink.into()),
                    ("coral".into(), bad_ink.into()),
                    ("bubble_surface".into(), format!("{paper}40")),
                    ("stage_border".into(), format!("{bad_ink}60")),
                ]),
            };
            let pal = DesktopSkinPalette::from_theme_pack(&hostile_pack);
            assert_eq!(pal.bubble_surface.a(), 255);
            assert_eq!(pal.stage_border.a(), 255);
            assert!(
                wcag_contrast(pal.text_primary, pal.surface) >= 7.0,
                "{mode:?} text_primary vs surface 未自动修复"
            );
            assert!(
                wcag_contrast(pal.text_primary, pal.stage_card) >= 7.0,
                "{mode:?} text_primary vs stage_card 未自动修复"
            );
            for ink in [
                pal.text_secondary,
                pal.text_muted,
                pal.caramel,
                pal.sapphire,
                pal.sage,
                pal.coral,
            ] {
                assert!(wcag_contrast(ink, pal.surface) >= 4.5);
                assert!(wcag_contrast(ink, pal.stage_card) >= 4.5);
            }
            assert!(wcag_contrast(pal.on_accent, pal.caramel) >= 4.5);
            assert!(wcag_contrast(pal.on_accent, pal.primary_button_fill) >= 4.5);
        }

        // 验证 Context 临时主题覆写与 resolve_effective_desktop_skin 回退逻辑
        let ctx = egui::Context::default();
        let mut settings = crate::config::Settings {
            desktop_skin: DesktopSkinPreset::WarmPorcelain,
            ..Default::default()
        };
        assert!(!is_custom_theme_active(&ctx));

        let custom_pack = PawThemePack {
            schema_version: 1,
            id: "midnight-probe".into(),
            name: "测试包".into(),
            author: "Pawkit".into(),
            version: "1.0.0".into(),
            description: String::new(),
            mode: ThemeMode::Dark,
            paper: "#161420".into(),
            ink: "#F6F4FC".into(),
            accent: "#9E7BFF".into(),
            primary_button_fill: None,
            glass_alpha: 230,
            uses_backdrop_blur: false,
            is_borderless_black: false,
            overrides: BTreeMap::new(),
        };
        let custom_pal = DesktopSkinPalette::from_theme_pack(&custom_pack);
        set_custom_theme_override(&ctx, Some(custom_pal));
        assert!(is_custom_theme_active(&ctx));

        // 未选中 custom_theme_pack_id 时回退至内置皮肤
        settings.custom_theme_pack_id = None;
        let builtin = resolve_effective_desktop_skin(&ctx, &settings, 12 * 60, false);
        assert_eq!(builtin, DesktopSkinPalette::warm_porcelain());
        assert!(!is_custom_theme_active(&ctx));

        // 选中 custom_theme_pack_id 且存在覆写时启用自定义色板
        settings.custom_theme_pack_id = Some("midnight-probe".into());
        let effective = resolve_effective_desktop_skin(&ctx, &settings, 12 * 60, false);
        assert_eq!(effective, custom_pal);
        assert!(is_custom_theme_active(&ctx));

        // 清空覆写后安全回退
        set_custom_theme_override(&ctx, None);
        assert!(!is_custom_theme_active(&ctx));
        let fallback = resolve_effective_desktop_skin(&ctx, &settings, 12 * 60, false);
        assert_eq!(fallback, DesktopSkinPalette::warm_porcelain());
    }

    #[test]
    fn audit_color_contrast_auto_corrects_low_contrast_accent_to_wcag_target() {
        use crate::ui::theme::{audit_color_contrast, wcag_contrast_ratio};

        let white = Color32::WHITE;
        let pale_yellow = Color32::from_rgb(245, 240, 180);
        let (fixed, raw_ratio, adjusted) = audit_color_contrast(pale_yellow, white, 4.5);
        assert!(adjusted, "淡黄在白底上初始对比度不足，应触发自动校正");
        assert!(raw_ratio < 4.5);
        assert!(
            wcag_contrast_ratio(fixed, white) >= 4.5,
            "自动校正后对比度应达到 4.5:1，实际 {:.2}",
            wcag_contrast_ratio(fixed, white)
        );

        let dark_ink = Color32::from_rgb(24, 34, 48);
        let (unchanged, high_ratio, was_adjusted) = audit_color_contrast(dark_ink, white, 4.5);
        assert!(!was_adjusted);
        assert!(high_ratio >= 10.0);
        assert_eq!(unchanged, dark_ink);
    }
}
