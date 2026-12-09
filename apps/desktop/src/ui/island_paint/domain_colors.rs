use super::rgb;
use crate::config::PawTab;
use crate::ui::theme::{ensure_contrast_over, mix_rgb, DesktopSkinPalette};
use eframe::egui::Color32;

// ==================== 1. 页面领域语义色体系 ====================

/// 单页领域语义色包（支持纯黑原生彩色语义与浅色纸墨自适应）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PageDomainColors {
    /// 主强调色（标题高亮词、进度环主色、百分比数字）
    pub accent: Color32,
    /// 高亮副色（如饮水亮青水滴 `#66DBFF`、专注暖珊瑚 `#FFA29A`）
    pub accent_bright: Color32,
    /// 渐变终点色（如专注环底部 `#F23046`）
    pub accent_end: Color32,
    /// 状态警示/副阶段色（如专注休息绿 `#76C497`、久坐超时琥珀黄 `#FFC43D`）
    pub warn_accent: Color32,
    /// 领域主操作胶囊底色（如饮水深海蓝 `#0D4580`、久坐森林绿 `#185434`、浅色柔彩底）
    pub accent_pill_bg: Color32,
    /// 领域主操作胶囊悬停底色
    pub accent_pill_hover: Color32,
    /// 领域主操作胶囊前景文字/图标色（保证对 `accent_pill_bg` 满足 WCAG >= 4.5:1）
    pub accent_pill_fg: Color32,
    /// 环形进度轨道底色（如专注暗红 `#3A161A`、饮水深海轨 `#0F2640`、浅色 16% 同源淡底）
    pub ring_track: Color32,
    /// 页面内嵌卡片底色（玄墨纯黑下为 `#161618`）
    pub card_bg: Color32,
    /// 页面中性次级胶囊底色（玄墨纯黑下为 `#28282B`）
    pub chip_bg: Color32,
    /// 页面中性次级胶囊悬停底色（玄墨纯黑下为 `#38383C`）
    pub chip_hover: Color32,
}

struct RawDomainSpec {
    accent: Color32,
    bright: Color32,
    end: Color32,
    warn: Color32,
    dark_pill_bg: Color32,
    dark_pill_hover: Color32,
    dark_pill_fg: Color32,
    dark_ring_track: Color32,
}

fn build_domain_colors(spec: RawDomainSpec, skin: &DesktopSkinPalette) -> PageDomainColors {
    let card_bg = if skin.is_borderless_black {
        rgb(22, 22, 24)
    } else {
        skin.stage_card
    };
    let chip_bg = if skin.is_borderless_black {
        rgb(40, 40, 43)
    } else {
        skin.neutral_chip
    };
    let chip_hover = if skin.is_borderless_black {
        rgb(56, 56, 60)
    } else {
        skin.neutral_chip_hover
    };

    let readable = |c: Color32| {
        let over_surface = ensure_contrast_over(c, skin.surface, 4.5);
        ensure_contrast_over(over_surface, card_bg, 4.5)
    };

    let accent = readable(spec.accent);
    let accent_bright = readable(spec.bright);
    let accent_end = readable(spec.end);
    let warn_accent = readable(spec.warn);

    if skin.is_dark {
        let pill_bg = if skin.is_fluid_cloud {
            mix_rgb(skin.stage_card, spec.dark_pill_bg, 0.78)
        } else {
            spec.dark_pill_bg
        };
        let pill_hover = if skin.is_fluid_cloud {
            mix_rgb(skin.surface_elevated, spec.dark_pill_hover, 0.80)
        } else {
            spec.dark_pill_hover
        };
        let pill_fg = ensure_contrast_over(spec.dark_pill_fg, pill_bg, 4.5);
        let ring_track = if skin.is_borderless_black {
            spec.dark_ring_track
        } else {
            mix_rgb(card_bg, spec.accent, 0.18)
        };
        PageDomainColors {
            accent,
            accent_bright,
            accent_end,
            warn_accent,
            accent_pill_bg: pill_bg,
            accent_pill_hover: pill_hover,
            accent_pill_fg: pill_fg,
            ring_track,
            card_bg,
            chip_bg,
            chip_hover,
        }
    } else {
        let pill_bg = mix_rgb(skin.surface, spec.accent, 0.18);
        let pill_hover = mix_rgb(skin.surface, spec.accent, 0.26);
        let pill_fg = ensure_contrast_over(accent, pill_bg, 4.5);
        let ring_track = mix_rgb(skin.surface, accent, 0.16);
        PageDomainColors {
            accent,
            accent_bright,
            accent_end,
            warn_accent,
            accent_pill_bg: pill_bg,
            accent_pill_hover: pill_hover,
            accent_pill_fg: pill_fg,
            ring_track,
            card_bg,
            chip_bg,
            chip_hover,
        }
    }
}

pub(super) fn is_custom_palette(skin: &DesktopSkinPalette) -> bool {
    static BUILTINS: std::sync::OnceLock<[DesktopSkinPalette; 8]> = std::sync::OnceLock::new();
    let builtins = BUILTINS.get_or_init(|| {
        [
            DesktopSkinPalette::classic_black(),
            DesktopSkinPalette::warm_porcelain(),
            DesktopSkinPalette::mist_mica(),
            DesktopSkinPalette::amber_dusk(),
            DesktopSkinPalette::mocha_night(),
            DesktopSkinPalette::fluid_cloud(),
            DesktopSkinPalette::sakura_mist(),
            DesktopSkinPalette::liquid_glass(),
        ]
    });
    !builtins.contains(skin)
}

fn build_custom_domain_colors(
    primary: Color32,
    secondary: Color32,
    warn: Color32,
    skin: &DesktopSkinPalette,
) -> PageDomainColors {
    let card_bg = skin.stage_card;
    let chip_bg = skin.neutral_chip;
    let chip_hover = skin.neutral_chip_hover;

    let readable = |c: Color32| {
        let over_surface = ensure_contrast_over(c, skin.surface, 4.5);
        ensure_contrast_over(over_surface, card_bg, 4.5)
    };

    let accent = readable(primary);
    let accent_bright = readable(mix_rgb(
        accent,
        if skin.is_dark {
            Color32::WHITE
        } else {
            skin.text_primary
        },
        0.16,
    ));
    let accent_end = readable(secondary);
    let warn_accent = readable(warn);
    let base_surface = if skin.is_dark { card_bg } else { skin.surface };
    let pill_bg = mix_rgb(base_surface, accent, if skin.is_dark { 0.28 } else { 0.16 });
    let pill_hover = mix_rgb(base_surface, accent, if skin.is_dark { 0.38 } else { 0.24 });
    let pill_fg = ensure_contrast_over(
        if skin.is_dark {
            skin.text_primary
        } else {
            accent
        },
        pill_bg,
        4.5,
    );
    let ring_track = mix_rgb(base_surface, accent, 0.18);
    PageDomainColors {
        accent,
        accent_bright,
        accent_end,
        warn_accent,
        accent_pill_bg: pill_bg,
        accent_pill_hover: pill_hover,
        accent_pill_fg: pill_fg,
        ring_track,
        card_bg,
        chip_bg,
        chip_hover,
    }
}

/// 晨昏随行先解析壳层，再沿用对应时段的页内语义色。黄昏使用自身暖色基底；
/// 自定义主题包返回中性分支，防止内置预设硬编码色覆写用户主题。
pub(crate) fn effective_page_preset(
    preset: crate::config::DesktopSkinPreset,
    skin: &DesktopSkinPalette,
) -> crate::config::DesktopSkinPreset {
    use crate::config::DesktopSkinPreset::*;
    if is_custom_palette(skin) {
        return if skin.is_dark { MochaNight } else { SakuraMist };
    }
    match preset {
        FollowDaylight if skin.is_dark => ClassicBlack,
        FollowDaylight if skin.is_frosted => MistMica,
        FollowDaylight if !skin.is_dusk => WarmPorcelain,
        _ => preset,
    }
}

/// 解析指定分页在当前桌面皮肤下的领域语义色包。
pub fn page_domain_colors(tab: PawTab, skin: &DesktopSkinPalette) -> PageDomainColors {
    if is_custom_palette(skin) {
        return match tab {
            PawTab::Music => {
                let card_bg = skin.stage_card;
                let accent = ensure_contrast_over(
                    ensure_contrast_over(skin.caramel, skin.surface, 4.5),
                    card_bg,
                    4.5,
                );
                let warn_accent = ensure_contrast_over(
                    ensure_contrast_over(skin.coral, skin.surface, 4.5),
                    card_bg,
                    4.5,
                );
                let pill_bg = skin.selected_pill;
                PageDomainColors {
                    accent,
                    accent_bright: accent,
                    accent_end: accent,
                    warn_accent,
                    accent_pill_bg: pill_bg,
                    accent_pill_hover: skin.neutral_chip_hover,
                    accent_pill_fg: ensure_contrast_over(skin.text_primary, pill_bg, 4.5),
                    ring_track: skin.rail_track,
                    card_bg,
                    chip_bg: skin.neutral_chip,
                    chip_hover: skin.neutral_chip_hover,
                }
            }
            PawTab::Focus => {
                build_custom_domain_colors(skin.caramel, skin.caramel, skin.sage, skin)
            }
            PawTab::Water => {
                build_custom_domain_colors(skin.sapphire, skin.caramel, skin.sage, skin)
            }
            PawTab::Sedentary => {
                build_custom_domain_colors(skin.sage, skin.caramel, skin.coral, skin)
            }
            PawTab::Todo => {
                build_custom_domain_colors(skin.caramel, skin.sage, skin.sapphire, skin)
            }
            PawTab::Weather => {
                build_custom_domain_colors(skin.caramel, skin.sapphire, skin.coral, skin)
            }
            PawTab::Calendar => {
                build_custom_domain_colors(skin.caramel, skin.sapphire, skin.coral, skin)
            }
            PawTab::Shelf | PawTab::Clipboard => {
                build_custom_domain_colors(skin.caramel, skin.sapphire, skin.coral, skin)
            }
            PawTab::Mail => {
                build_custom_domain_colors(skin.sage, skin.caramel, skin.coral, skin)
            }
            PawTab::AiQuota => {
                build_custom_domain_colors(skin.caramel, skin.sapphire, skin.coral, skin)
            }
            PawTab::Care => {
                build_custom_domain_colors(skin.sage, skin.caramel, skin.coral, skin)
            }
            PawTab::Wireless => {
                build_custom_domain_colors(skin.sapphire, skin.caramel, skin.coral, skin)
            }
            PawTab::Stock => {
                build_custom_domain_colors(skin.coral, skin.caramel, skin.sage, skin)
            }
            PawTab::Perf => {
                build_custom_domain_colors(skin.sapphire, skin.sage, skin.coral, skin)
            }
            PawTab::Toolbox => {
                build_custom_domain_colors(skin.sapphire, skin.sage, skin.caramel, skin)
            }
        };
    }
    match tab {
        PawTab::Music => {
            let card_bg = if skin.is_borderless_black {
                rgb(22, 22, 24)
            } else {
                skin.stage_card
            };
            let chip_bg = if skin.is_borderless_black {
                rgb(40, 40, 43)
            } else {
                skin.neutral_chip
            };
            let chip_hover = if skin.is_borderless_black {
                rgb(56, 56, 60)
            } else {
                skin.neutral_chip_hover
            };
            let pill_bg = if skin.is_borderless_black {
                Color32::from_gray(39)
            } else {
                skin.selected_pill
            };
            let pill_hover = if skin.is_borderless_black {
                Color32::from_gray(47)
            } else {
                chip_hover
            };
            PageDomainColors {
                accent: skin.text_primary,
                accent_bright: skin.text_primary,
                accent_end: skin.caramel,
                warn_accent: skin.caramel,
                accent_pill_bg: pill_bg,
                accent_pill_hover: pill_hover,
                accent_pill_fg: ensure_contrast_over(skin.text_primary, pill_bg, 4.5),
                ring_track: if skin.is_borderless_black {
                    rgb(36, 36, 39)
                } else {
                    skin.rail_track
                },
                card_bg,
                chip_bg,
                chip_hover,
            }
        }
        PawTab::Focus => build_domain_colors(
            RawDomainSpec {
                accent: rgb(253, 104, 92),      // #FD685C
                bright: rgb(255, 162, 154),     // #FFA29A
                end: rgb(242, 48, 70),          // #F23046
                warn: rgb(118, 196, 151),       // #76C497 (Break)
                dark_pill_bg: rgb(74, 37, 37),  // #4A2525
                dark_pill_hover: rgb(92, 46, 46),
                dark_pill_fg: rgb(255, 182, 176),
                dark_ring_track: rgb(58, 22, 26), // #3A161A
            },
            skin,
        ),
        PawTab::Water => build_domain_colors(
            RawDomainSpec {
                accent: rgb(62, 172, 248),       // #3EACF8
                bright: rgb(102, 219, 255),      // #66DBFF
                end: rgb(37, 130, 216),
                warn: rgb(48, 209, 88),
                dark_pill_bg: rgb(13, 69, 128),  // #0D4580
                dark_pill_hover: rgb(22, 92, 165),
                dark_pill_fg: Color32::WHITE,
                dark_ring_track: rgb(15, 38, 64), // #0F2640
            },
            skin,
        ),
        PawTab::Sedentary => build_domain_colors(
            RawDomainSpec {
                accent: rgb(70, 200, 125),       // #46C87D
                bright: rgb(150, 230, 180),
                end: rgb(46, 168, 102),
                warn: rgb(255, 196, 61),         // #FFC43D (Overdue)
                dark_pill_bg: rgb(24, 84, 52),   // #185434
                dark_pill_hover: rgb(30, 104, 64),
                dark_pill_fg: Color32::WHITE,
                dark_ring_track: rgb(16, 48, 32), // #103020
            },
            skin,
        ),
        PawTab::Todo => build_domain_colors(
            RawDomainSpec {
                accent: rgb(48, 209, 88),        // #30D158
                bright: rgb(94, 226, 126),
                end: rgb(36, 178, 72),
                warn: rgb(62, 172, 248),
                dark_pill_bg: rgb(21, 77, 38),
                dark_pill_hover: rgb(28, 96, 48),
                dark_pill_fg: Color32::WHITE,
                dark_ring_track: rgb(18, 51, 28),
            },
            skin,
        ),
        PawTab::Weather => build_domain_colors(
            RawDomainSpec {
                accent: rgb(255, 196, 72),
                bright: rgb(255, 224, 120),
                end: rgb(255, 168, 44),
                warn: rgb(255, 166, 77),
                dark_pill_bg: rgb(66, 48, 20),
                dark_pill_hover: rgb(84, 62, 26),
                dark_pill_fg: rgb(255, 232, 172),
                dark_ring_track: rgb(46, 36, 20),
            },
            skin,
        ),
        PawTab::Calendar => build_domain_colors(
            RawDomainSpec {
                accent: rgb(82, 162, 255),       // #52A2FF
                bright: rgb(130, 190, 255),
                end: rgb(37, 99, 235),
                warn: rgb(253, 104, 92),
                dark_pill_bg: rgb(22, 54, 99),
                dark_pill_hover: rgb(30, 70, 126),
                dark_pill_fg: Color32::WHITE,
                dark_ring_track: rgb(19, 39, 68),
            },
            skin,
        ),
        PawTab::Shelf | PawTab::Clipboard => build_domain_colors(
            RawDomainSpec {
                accent: rgb(62, 172, 248),
                bright: rgb(102, 219, 255),
                end: rgb(37, 99, 235),
                warn: rgb(242, 48, 70),
                dark_pill_bg: rgb(20, 58, 102),
                dark_pill_hover: rgb(28, 76, 130),
                dark_pill_fg: Color32::WHITE,
                dark_ring_track: rgb(20, 40, 64),
            },
            skin,
        ),
        PawTab::Mail => build_domain_colors(
            RawDomainSpec {
                accent: rgb(48, 209, 88),        // #30D158 (OTP code)
                bright: rgb(94, 226, 126),
                end: rgb(62, 172, 248),
                warn: rgb(253, 104, 92),
                dark_pill_bg: rgb(21, 77, 38),
                dark_pill_hover: rgb(28, 96, 48),
                dark_pill_fg: Color32::WHITE,
                dark_ring_track: rgb(18, 51, 28),
            },
            skin,
        ),
        PawTab::AiQuota => build_domain_colors(
            RawDomainSpec {
                accent: rgb(179, 116, 255),
                bright: rgb(208, 168, 255),
                end: rgb(99, 102, 241),
                warn: rgb(255, 196, 61),
                dark_pill_bg: rgb(46, 27, 82),
                dark_pill_hover: rgb(60, 36, 106),
                dark_pill_fg: Color32::WHITE,
                dark_ring_track: rgb(34, 22, 59),
            },
            skin,
        ),
        PawTab::Care => build_domain_colors(
            RawDomainSpec {
                accent: rgb(78, 212, 138),       // #4ED48A
                bright: rgb(128, 232, 174),
                end: rgb(46, 168, 102),
                warn: rgb(255, 123, 120),        // #FF7B78
                dark_pill_bg: rgb(23, 78, 49),
                dark_pill_hover: rgb(30, 98, 62),
                dark_pill_fg: Color32::WHITE,
                dark_ring_track: rgb(18, 48, 32),
            },
            skin,
        ),
        PawTab::Wireless => build_domain_colors(
            RawDomainSpec {
                accent: rgb(56, 189, 248),       // #38BDF8
                bright: rgb(125, 211, 252),      // #7DD3FC
                end: rgb(37, 99, 235),           // #2563EB
                warn: rgb(251, 191, 36),         // #FBBF24
                dark_pill_bg: rgb(14, 58, 96),
                dark_pill_hover: rgb(20, 78, 128),
                dark_pill_fg: Color32::WHITE,
                dark_ring_track: rgb(15, 39, 64),
            },
            skin,
        ),
        PawTab::Stock => build_domain_colors(
            RawDomainSpec {
                accent: rgb(239, 83, 80),        // #EF5350
                bright: rgb(255, 138, 128),      // #FF8A80
                end: rgb(211, 47, 47),           // #D32F2F
                warn: rgb(38, 166, 154),         // #26A69A
                dark_pill_bg: rgb(72, 30, 32),
                dark_pill_hover: rgb(92, 38, 40),
                dark_pill_fg: Color32::WHITE,
                dark_ring_track: rgb(52, 22, 24),
            },
            skin,
        ),
        PawTab::Perf => build_domain_colors(
            RawDomainSpec {
                accent: rgb(14, 165, 233),       // #0EA5E9 澄澈性能蓝
                bright: rgb(56, 189, 248),       // #38BDF8
                end: rgb(2, 132, 199),           // #0284C7
                warn: rgb(249, 115, 22),         // #F97316
                dark_pill_bg: rgb(16, 62, 86),
                dark_pill_hover: rgb(22, 84, 116),
                dark_pill_fg: Color32::WHITE,
                dark_ring_track: rgb(14, 42, 60),
            },
            skin,
        ),
        PawTab::Toolbox => build_domain_colors(
            RawDomainSpec {
                accent: rgb(45, 212, 191),       // #2DD4BF 青碧色百宝袋工具主题
                bright: rgb(94, 234, 212),       // #5EEAD4
                end: rgb(13, 148, 136),          // #0D9488
                warn: rgb(251, 191, 36),         // #FBBF24
                dark_pill_bg: rgb(17, 68, 66),
                dark_pill_hover: rgb(24, 92, 89),
                dark_pill_fg: Color32::WHITE,
                dark_ring_track: rgb(15, 48, 46),
            },
            skin,
        ),
    }
}

/// 专注页「休息阶段」专属柔和鼠尾草绿语义色包（`#76C497`）。
pub fn focus_break_domain_colors(skin: &DesktopSkinPalette) -> PageDomainColors {
    if is_custom_palette(skin) {
        return build_custom_domain_colors(skin.sage, skin.sage, skin.coral, skin);
    }
    build_domain_colors(
        RawDomainSpec {
            accent: rgb(118, 196, 151),
            bright: rgb(164, 224, 188),
            end: rgb(88, 160, 120),
            warn: rgb(253, 104, 92),
            dark_pill_bg: rgb(34, 68, 50),
            dark_pill_hover: rgb(44, 86, 64),
            dark_pill_fg: rgb(206, 242, 220),
            dark_ring_track: rgb(28, 46, 36),
        },
        skin,
    )
}

/// 久坐页「到点超时」专属暖琥珀黄语义色包（`#FFC43D`）。
pub fn sedentary_overdue_domain_colors(skin: &DesktopSkinPalette) -> PageDomainColors {
    if is_custom_palette(skin) {
        return build_custom_domain_colors(skin.coral, skin.caramel, skin.coral, skin);
    }
    build_domain_colors(
        RawDomainSpec {
            accent: rgb(255, 196, 61),
            bright: rgb(255, 218, 118),
            end: rgb(240, 158, 36),
            warn: rgb(253, 104, 92),
            dark_pill_bg: rgb(78, 56, 16),
            dark_pill_hover: rgb(98, 70, 22),
            dark_pill_fg: rgb(255, 236, 178),
            dark_ring_track: rgb(52, 38, 14),
        },
        skin,
    )
}
