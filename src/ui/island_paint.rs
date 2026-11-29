//! 灵动岛原生语义调色板、双色调标题、全矢量图标图元与「流彩云境 FluidCloud」着色网格引擎。
//!
//! 设计原则：
//! - 全部图标采用纯几何矢量绘制（零字体符号依赖、零平台 Emoji 色差）；
//! - 领域语义色在深色皮肤（玄墨纯黑、夜幕暗璃、流彩云境）保留鲜明原生色相，
//!   在浅色皮肤（暖瓷奶霜、雪雾透璃、绯樱轻雾、黄昏暖琥、液态玻璃）自动校准至 WCAG AA (`>= 4.5:1`) 并匹配浅彩胶囊底；
//! - `FluidCloud` 提供与封面主色联动的中性微灰雾底、光标散光、播放头追光彗尾及 1 物理像素抗锯齿羽化网格。

use crate::config::PawTab;
use crate::ui::theme::{
    active_desktop_skin, ensure_contrast_over, mix_rgb, paint_crisp_galley, tfont,
    DesktopSkinPalette, Surface, TypeRole,
};
use eframe::egui::{self, Color32, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Vec2};
use std::f32::consts::{FRAC_PI_2, PI, TAU};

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

#[inline]
const fn rgb(r: u8, g: u8, b: u8) -> Color32 {
    Color32::from_rgb(r, g, b)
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

fn is_custom_palette(skin: &DesktopSkinPalette) -> bool {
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

// ==================== 2. 双色调标题排版助手 ====================

/// 绘制灵动岛标志性双色调粗体页标题（如 `健康` 白 + `提醒` 蓝/绿），物理像素对齐并返回总包围盒。
#[allow(clippy::too_many_arguments)]
pub fn paint_dual_tone_title(
    painter: &egui::Painter,
    pos: Pos2,
    prefix: &str,
    highlight: &str,
    size: f32,
    s: f32,
    primary_ink: Color32,
    accent_ink: Color32,
) -> Rect {
    let role = if size >= 17.5 {
        TypeRole::Title1
    } else {
        TypeRole::Title2
    };
    let font = tfont(Surface::Panel, role, s);
    let mut cursor_x = pos.x;
    let mut max_h = font.size.max(1.0);

    if !prefix.is_empty() {
        let g1 = painter.layout_no_wrap(prefix.to_owned(), font.clone(), primary_ink);
        let sz = g1.size();
        max_h = max_h.max(sz.y);
        paint_crisp_galley(painter, Pos2::new(cursor_x, pos.y), g1, primary_ink);
        cursor_x += sz.x;
        if !highlight.is_empty() {
            cursor_x += 1.2 * s;
        }
    }

    if !highlight.is_empty() {
        let g2 = painter.layout_no_wrap(highlight.to_owned(), font, accent_ink);
        let sz = g2.size();
        max_h = max_h.max(sz.y);
        paint_crisp_galley(painter, Pos2::new(cursor_x, pos.y), g2, accent_ink);
        cursor_x += sz.x;
    }

    Rect::from_min_size(pos, Vec2::new((cursor_x - pos.x).max(0.0), max_h))
}

// ==================== 3. 灵动岛几何矢量图元库 ====================

#[inline]
fn lerp_rgba(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let ch = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round().clamp(0.0, 255.0) as u8;
    Color32::from_rgba_premultiplied(
        ch(a.r(), b.r()),
        ch(a.g(), b.g()),
        ch(a.b(), b.b()),
        ch(a.a(), b.a()),
    )
}

#[inline]
fn fade_alpha(c: Color32, a: f32) -> Color32 {
    c.gamma_multiply(a.clamp(0.0, 1.0))
}

fn stroke_arc(
    painter: &egui::Painter,
    center: Pos2,
    r: f32,
    a0: f32,
    a1: f32,
    stroke_w: f32,
    color: Color32,
) {
    if r <= 0.1 || (a1 - a0).abs() <= 1e-4 {
        return;
    }
    let steps = (((a1 - a0).abs() / TAU) * 128.0).ceil().max(24.0) as usize;
    let pts: Vec<Pos2> = (0..=steps)
        .map(|i| {
            let a = a0 + (a1 - a0) * (i as f32 / steps as f32);
            Pos2::new(center.x + r * a.cos(), center.y + r * a.sin())
        })
        .collect();
    painter.add(egui::Shape::line(pts, Stroke::new(stroke_w, color)));
}

fn stroke_full_circle(
    painter: &egui::Painter,
    center: Pos2,
    r: f32,
    stroke_w: f32,
    color: Color32,
) {
    if r <= 0.1 {
        return;
    }
    const STEPS: usize = 64;
    let pts: Vec<Pos2> = (0..STEPS)
        .map(|i| {
            let a = TAU * (i as f32 / STEPS as f32);
            Pos2::new(center.x + r * a.cos(), center.y + r * a.sin())
        })
        .collect();
    painter.add(egui::Shape::closed_line(pts, Stroke::new(stroke_w, color)));
}

fn paint_radial_glow(painter: &egui::Painter, center: Pos2, radius: f32, color: Color32) {
    if radius <= 0.5 || color.a() == 0 {
        return;
    }
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(center, color);
    let n = 64usize;
    let mid_col = fade_alpha(color, 0.45);
    for i in 0..=n {
        let a = i as f32 / n as f32 * TAU;
        let dir = Vec2::angled(a);
        mesh.colored_vertex(center + dir * (radius * 0.45), mid_col);
        mesh.colored_vertex(center + dir * radius, Color32::TRANSPARENT);
    }
    for i in 0..n as u32 {
        let (m0, o0, m1, o1) = (1 + i * 2, 2 + i * 2, 3 + i * 2, 4 + i * 2);
        mesh.add_triangle(0, m0, m1);
        mesh.add_triangle(m0, o0, o1);
        mesh.add_triangle(m0, o1, m1);
    }
    painter.add(egui::Shape::mesh(mesh));
}

/// 两侧圆形翻页箭头按钮（`dir = -1.0` 左，`1.0` 右，纯三点折线无字体依赖）。
#[allow(clippy::too_many_arguments)]
pub fn paint_chevron_btn(
    painter: &egui::Painter,
    center: Pos2,
    radius: f32,
    dir: f32,
    hover_t: f32,
    press_t: f32,
    skin: &DesktopSkinPalette,
    s: f32,
) {
    let ht = hover_t.clamp(0.0, 1.0);
    let pt = press_t.clamp(0.0, 1.0);
    let k = if skin.is_liquid_glass {
        1.0 + 0.05 * ht - 0.10 * pt
    } else {
        1.0 - 0.08 * pt
    };
    let r = (radius * k).max(2.0);
    let fg = if skin.is_dark && !is_custom_palette(skin) {
        Color32::WHITE
    } else {
        skin.text_primary
    };
    if skin.is_liquid_glass {
        let orb_rect = Rect::from_center_size(center, Vec2::splat(r * 2.0));
        crate::ui::theme::paint_ios26_glass_droplet(
            painter,
            orb_rect,
            r,
            ht,
            pt,
            false,
            0.94,
            s,
        );
    } else {
        let bg = if skin.is_dark && !is_custom_palette(skin) {
            mix_rgb(rgb(48, 48, 51), rgb(78, 78, 82), ht)
        } else {
            mix_rgb(skin.neutral_chip, skin.neutral_chip_hover, ht)
        };
        painter.circle_filled(center, r, bg);
    }

    let unit = (radius / 9.0).max(0.6 * s) * k;
    let d = if dir >= 0.0 { 1.0 } else { -1.0 };
    let cx = center.x + d * (0.8 * ht + 0.6) * unit;
    let arm = 2.7 * unit;
    let pts = vec![
        Pos2::new(cx - d * arm * 0.75, center.y - arm),
        Pos2::new(cx + d * arm * 0.45, center.y),
        Pos2::new(cx - d * arm * 0.75, center.y + arm),
    ];
    painter.add(egui::Shape::line(
        pts,
        Stroke::new((1.6 * unit).max(1.2), fg),
    ));
}

/// 常驻灵动岛右侧 5 根律动音柱（`1.9pt` 宽，`3.5..11.5pt` 动态包络）。
pub fn paint_playback_bars(
    painter: &egui::Painter,
    center: Pos2,
    time: f32,
    playing: bool,
    color: Color32,
    s: f32,
) {
    let bw = 1.9 * s;
    let cr = 0.95 * s;
    for i in 0..5 {
        let phase = if playing {
            time * (5.0 + i as f32 * 0.7)
        } else {
            0.0
        } + i as f32 * 1.6;
        let h = (if playing {
            3.5 + (phase.sin() * 0.5 + 0.5) * 8.0
        } else {
            3.5
        }) * s;
        let x = center.x + (-7.8 + i as f32 * 3.9) * s;
        let rect = Rect::from_min_size(Pos2::new(x, center.y - h * 0.5), Vec2::new(bw, h));
        painter.rect_filled(rect, cr, color);
    }
}

/// 无底圈实心播放 ↔ 暂停无缝形变图元（`pause_t = 0.0` 为单块无接缝实心三角，`1.0` 为双竖条）。
pub fn paint_play_pause_morph(
    painter: &egui::Painter,
    center: Pos2,
    size: f32,
    pause_t: f32,
    color: Color32,
) {
    let t = pause_t.clamp(0.0, 1.0);
    let (w, h) = (size * 0.86, size);
    let bw = w * 0.34;
    let dx = w * 0.08 * (1.0 - t);
    if t <= 0.001 {
        let tri = vec![
            Pos2::new(center.x - w * 0.5 + dx, center.y - h * 0.5),
            Pos2::new(center.x + w * 0.5 + dx, center.y),
            Pos2::new(center.x - w * 0.5 + dx, center.y + h * 0.5),
        ];
        painter.add(egui::Shape::convex_polygon(tri, color, Stroke::NONE));
        return;
    }
    let l = |a: (f32, f32), b: (f32, f32)| -> Pos2 {
        Pos2::new(
            center.x + a.0 + (b.0 - a.0) * t,
            center.y + a.1 + (b.1 - a.1) * t,
        )
    };
    let left = vec![
        l((-w * 0.5 + dx, -h * 0.5), (-w * 0.5, -h * 0.5)),
        l((dx, -h * 0.25), (-w * 0.5 + bw, -h * 0.5)),
        l((dx, h * 0.25), (-w * 0.5 + bw, h * 0.5)),
        l((-w * 0.5 + dx, h * 0.5), (-w * 0.5, h * 0.5)),
    ];
    let right = vec![
        l((dx, -h * 0.25), (w * 0.5 - bw, -h * 0.5)),
        l((w * 0.5 + dx, -0.01), (w * 0.5, -h * 0.5)),
        l((w * 0.5 + dx, 0.01), (w * 0.5, h * 0.5)),
        l((dx, h * 0.25), (w * 0.5 - bw, h * 0.5)),
    ];
    painter.add(egui::Shape::convex_polygon(left, color, Stroke::NONE));
    painter.add(egui::Shape::convex_polygon(right, color, Stroke::NONE));
}

/// 双实心三角上一曲/下一曲图标（`dir = -1.0` 上一曲，`1.0` 下一曲）。
pub fn paint_skip_triangles(
    painter: &egui::Painter,
    center: Pos2,
    dir: f32,
    size: f32,
    color: Color32,
) {
    let u = size / 12.0;
    let d = if dir >= 0.0 { 1.0 } else { -1.0 };
    for side in [-1.0_f32, 1.0] {
        let x = center.x + side * 4.3 * u;
        let tri = vec![
            Pos2::new(x - d * 4.6 * u, center.y - 6.0 * u),
            Pos2::new(x + d * 4.6 * u, center.y),
            Pos2::new(x - d * 4.6 * u, center.y + 6.0 * u),
        ];
        painter.add(egui::Shape::convex_polygon(tri, color, Stroke::NONE));
    }
}

/// 扬声器 + 双声波弧 / 静音叉号。
pub fn paint_speaker_icon(
    painter: &egui::Painter,
    center: Pos2,
    muted: bool,
    color: Color32,
    s: f32,
) {
    painter.rect_filled(
        Rect::from_min_size(
            Pos2::new(center.x - 7.0 * s, center.y - 2.8 * s),
            Vec2::new(4.0 * s, 5.6 * s),
        ),
        0.8 * s,
        color,
    );
    let cone = vec![
        Pos2::new(center.x - 4.0 * s, center.y - 2.8 * s),
        Pos2::new(center.x + 0.5 * s, center.y - 6.0 * s),
        Pos2::new(center.x + 0.5 * s, center.y + 6.0 * s),
        Pos2::new(center.x - 4.0 * s, center.y + 2.8 * s),
    ];
    painter.add(egui::Shape::convex_polygon(cone, color, Stroke::NONE));
    let sw = (1.4 * s).max(1.0);
    if muted {
        let st = Stroke::new(sw, color);
        painter.line_segment(
            [
                Pos2::new(center.x + 4.0 * s, center.y - 2.7 * s),
                Pos2::new(center.x + 9.0 * s, center.y + 2.7 * s),
            ],
            st,
        );
        painter.line_segment(
            [
                Pos2::new(center.x + 4.0 * s, center.y + 2.7 * s),
                Pos2::new(center.x + 9.0 * s, center.y - 2.7 * s),
            ],
            st,
        );
    } else {
        let origin = Pos2::new(center.x - 0.8 * s, center.y);
        stroke_arc(painter, origin, 5.4 * s, -0.7, 0.7, sw, color);
        stroke_arc(painter, origin, 8.5 * s, -0.7, 0.7, sw, fade_alpha(color, 0.6));
    }
}

/// 双八分音符（空专辑封面占位图元）。
pub fn paint_music_note_icon(
    painter: &egui::Painter,
    center: Pos2,
    size: f32,
    color: Color32,
) {
    let s = size;
    painter.circle_filled(
        Pos2::new(center.x - s * 0.24, center.y + s * 0.28),
        s * 0.14,
        color,
    );
    painter.circle_filled(
        Pos2::new(center.x + s * 0.26, center.y + s * 0.18),
        s * 0.14,
        color,
    );
    let stem = Stroke::new((s * 0.065).max(1.3), color);
    painter.line_segment(
        [
            Pos2::new(center.x - s * 0.11, center.y + s * 0.28),
            Pos2::new(center.x - s * 0.11, center.y - s * 0.30),
        ],
        stem,
    );
    painter.line_segment(
        [
            Pos2::new(center.x + s * 0.39, center.y + s * 0.18),
            Pos2::new(center.x + s * 0.39, center.y - s * 0.42),
        ],
        stem,
    );
    let beam = vec![
        Pos2::new(center.x - s * 0.14, center.y - s * 0.30),
        Pos2::new(center.x + s * 0.42, center.y - s * 0.42),
        Pos2::new(center.x + s * 0.42, center.y - s * 0.30),
        Pos2::new(center.x - s * 0.14, center.y - s * 0.18),
    ];
    painter.add(egui::Shape::convex_polygon(beam, color, Stroke::NONE));
}

/// 专注环中心秒表图元（`hand_rad` 为指针顺时针弧度）。
pub fn paint_stopwatch_icon(
    painter: &egui::Painter,
    center: Pos2,
    r: f32,
    hand_rad: f32,
    color: Color32,
    s: f32,
) {
    let u = (r / 15.5).max(0.4 * s);
    let dial_c = Pos2::new(center.x, center.y + 2.0 * u);
    painter.circle_stroke(dial_c, r, Stroke::new((3.0 * u).max(1.4), color));
    painter.rect_filled(
        Rect::from_min_size(
            Pos2::new(center.x - 6.8 * u, center.y - r - 6.0 * u),
            Vec2::new(13.6 * u, 3.6 * u),
        ),
        1.6 * u,
        color,
    );
    painter.rect_filled(
        Rect::from_min_size(
            Pos2::new(center.x - 1.8 * u, center.y - r - 3.0 * u),
            Vec2::new(3.6 * u, 4.0 * u),
        ),
        1.0 * u,
        color,
    );
    let lug = (-FRAC_PI_2 + 0.78_f32).sin_cos();
    painter.line_segment(
        [
            Pos2::new(dial_c.x + lug.1 * (r + 2.5 * u), dial_c.y + lug.0 * (r + 2.5 * u)),
            Pos2::new(dial_c.x + lug.1 * (r + 6.0 * u), dial_c.y + lug.0 * (r + 6.0 * u)),
        ],
        Stroke::new((3.4 * u).max(1.5), color),
    );
    let a = -FRAC_PI_2 + hand_rad;
    painter.line_segment(
        [
            dial_c,
            Pos2::new(dial_c.x + a.cos() * r * 0.62, dial_c.y + a.sin() * r * 0.62),
        ],
        Stroke::new((3.0 * u).max(1.4), color),
    );
    painter.circle_filled(dial_c, (2.0 * u).max(1.1), color);
}

/// 休息阶段热茶杯与袅袅热气图元。
pub fn paint_teacup_break(
    painter: &egui::Painter,
    center: Pos2,
    r: f32,
    time: f32,
    color: Color32,
    s: f32,
) {
    let u = (r / 7.2).max(0.5 * s);
    let cup_rect = Rect::from_min_size(
        Pos2::new(center.x - 5.6 * u, center.y - 1.5 * u),
        Vec2::new(10.0 * u, 7.5 * u),
    );
    painter.rect_filled(cup_rect, 2.7 * u, color);
    let tea_fill = mix_rgb(color, rgb(225, 170, 83), 0.72);
    painter.rect_filled(
        Rect::from_min_size(
            Pos2::new(center.x - 4.4 * u, center.y - 0.8 * u),
            Vec2::new(7.6 * u, 2.0 * u),
        ),
        1.0 * u,
        tea_fill,
    );
    stroke_arc(
        painter,
        Pos2::new(center.x + 4.8 * u, center.y + 1.1 * u),
        2.7 * u,
        -FRAC_PI_2,
        FRAC_PI_2,
        (1.15 * u).max(1.0),
        color,
    );
    painter.line_segment(
        [
            Pos2::new(center.x - 6.5 * u, center.y + 7.3 * u),
            Pos2::new(center.x + 6.5 * u, center.y + 7.3 * u),
        ],
        Stroke::new((0.95 * u).max(1.0), color),
    );
    let steam_col = fade_alpha(color, 0.65);
    for dx in [-2.8_f32, 1.0] {
        let lift = if time > 0.0 {
            (time * 0.85 + dx).sin() * 0.45 * u
        } else {
            0.0
        };
        let pts = vec![
            Pos2::new(center.x + dx * u, center.y - 3.5 * u),
            Pos2::new(center.x + (dx + 0.7) * u, center.y - 5.2 * u - lift),
            Pos2::new(center.x + dx * u, center.y - 7.5 * u - lift),
        ];
        painter.add(egui::Shape::line(
            pts,
            Stroke::new((0.85 * u).max(1.0), steam_col),
        ));
    }
}

/// 286° 开口重置圆弧 + 切向箭头（`spin_rad` 支持点击旋转一整圈）。
pub fn paint_reset_spin(
    painter: &egui::Painter,
    center: Pos2,
    spin_rad: f32,
    color: Color32,
    s: f32,
) {
    let r = 5.6 * s;
    let a0 = -1.1 + spin_rad;
    let a1 = a0 + 5.0;
    stroke_arc(painter, center, r, a0, a1, (1.8 * s).max(1.2), color);
    let (sn, cs) = a0.sin_cos();
    let tip = Pos2::new(center.x + cs * r, center.y + sn * r);
    let t = Vec2::new(sn, -cs);
    let n = Vec2::new(cs, sn);
    let tri = vec![
        tip + t * (3.4 * s),
        tip + n * (2.8 * s) - t * (0.6 * s),
        tip - n * (2.8 * s) - t * (0.6 * s),
    ];
    painter.add(egui::Shape::convex_polygon(tri, color, Stroke::NONE));
}

/// 双轨横向滑块设置图标。
pub fn paint_sliders_icon(painter: &egui::Painter, center: Pos2, color: Color32, s: f32) {
    let st = Stroke::new((1.15 * s).max(1.0), color);
    for (dy, dx) in [(-2.4_f32, -2.0_f32), (2.4, 2.2)] {
        let y = center.y + dy * s;
        painter.line_segment(
            [Pos2::new(center.x - 5.0 * s, y), Pos2::new(center.x + 5.0 * s, y)],
            st,
        );
        painter.circle_filled(Pos2::new(center.x + dx * s, y), (1.9 * s).max(1.2), color);
    }
}

/// 相切连续几何水滴图元（尖顶 + 精确切角圆弧底）。
pub fn paint_droplet_icon(painter: &egui::Painter, center: Pos2, size: f32, color: Color32) {
    if size <= 1.0 {
        return;
    }
    let r = size * 0.34;
    let bulb = Pos2::new(center.x, center.y + size * 0.5 - r);
    let tip = Pos2::new(center.x, center.y - size * 0.5);
    let d = (bulb.y - tip.y).max(r + 1e-3);
    let phi = (r / d).clamp(-1.0, 1.0).acos();
    let n = 36usize;
    let mut pts = Vec::with_capacity(n + 2);
    pts.push(tip);
    for i in 0..=n {
        let b = phi + (TAU - 2.0 * phi) * (i as f32 / n as f32);
        pts.push(Pos2::new(bulb.x + r * b.sin(), bulb.y - r * b.cos()));
    }
    painter.add(egui::Shape::convex_polygon(pts, color, Stroke::NONE));
}

/// 人体工学办公转椅实心侧面剪影（靠背、坐垫、扶手、气压杆、底座与双滚轮）。
pub fn paint_chair_icon(painter: &egui::Painter, center: Pos2, scale: f32, color: Color32) {
    let k = scale.max(0.15);
    let pt = |dx: f32, dy: f32| Pos2::new(center.x + dx * k, center.y + dy * k);
    let bar = |a: (f32, f32), b: (f32, f32), w: f32| {
        let pa = pt(a.0, a.1);
        let pb = pt(b.0, b.1);
        let sw = (w * k).max(1.0);
        painter.line_segment([pa, pb], Stroke::new(sw, color));
        painter.circle_filled(pa, sw * 0.5, color);
        painter.circle_filled(pb, sw * 0.5, color);
    };
    bar((-9.0, -13.0), (-7.0, 0.5), 5.0);
    bar((-7.0, 2.0), (8.5, 2.0), 4.6);
    bar((-4.0, -4.5), (5.0, -4.5), 2.2);
    bar((3.5, -4.5), (3.5, 0.0), 2.2);
    bar((0.5, 4.0), (0.5, 10.0), 2.6);
    bar((-9.0, 11.0), (10.0, 11.0), 2.4);
    for dx in [-9.0_f32, 10.0] {
        painter.circle_filled(Pos2::new(center.x + dx * k, center.y + 14.0 * k), (2.0 * k).max(1.0), color);
    }
}

/// 置物架双层立体收纳盒 + 下落箭头图元（`drop_offset` 支持拖入悬停弹跳）。
pub fn paint_tray_icon(
    painter: &egui::Painter,
    center: Pos2,
    size: f32,
    drop_offset: f32,
    color: Color32,
    shade: Color32,
) {
    let u = (size / 30.0).max(0.2);
    let ay = center.y - 13.0 * u + drop_offset * u;
    painter.rect_filled(
        Rect::from_min_size(Pos2::new(center.x - 1.8 * u, ay), Vec2::new(3.6 * u, 8.0 * u)),
        1.0 * u,
        color,
    );
    painter.add(egui::Shape::convex_polygon(
        vec![
            Pos2::new(center.x - 6.0 * u, ay + 6.5 * u),
            Pos2::new(center.x + 6.0 * u, ay + 6.5 * u),
            Pos2::new(center.x, ay + 12.5 * u),
        ],
        color,
        Stroke::NONE,
    ));
    painter.add(egui::Shape::convex_polygon(
        vec![
            Pos2::new(center.x - 10.0 * u, center.y + 1.0 * u),
            Pos2::new(center.x + 10.0 * u, center.y + 1.0 * u),
            Pos2::new(center.x + 13.5 * u, center.y + 8.5 * u),
            Pos2::new(center.x - 13.5 * u, center.y + 8.5 * u),
        ],
        shade,
        Stroke::NONE,
    ));
    painter.rect_filled(
        Rect::from_min_size(
            Pos2::new(center.x - 14.0 * u, center.y + 8.0 * u),
            Vec2::new(28.0 * u, 8.5 * u),
        ),
        1.8 * u,
        color,
    );
    let notch: Vec<Pos2> = (0..=32)
        .map(|i| {
            let a = PI * (i as f32 / 32.0);
            Pos2::new(
                center.x + 4.6 * u * a.cos(),
                center.y + 8.0 * u + 3.6 * u * a.sin(),
            )
        })
        .collect();
    painter.add(egui::Shape::convex_polygon(notch, shade, Stroke::NONE));
}

/// 渐进式打勾笔迹（`progress` `0.0..=1.0`）。
pub fn paint_check_icon(
    painter: &egui::Painter,
    center: Pos2,
    size: f32,
    progress: f32,
    stroke_w: f32,
    color: Color32,
) {
    let t = progress.clamp(0.0, 1.0);
    let t1 = (t / 0.4).clamp(0.0, 1.0);
    if t1 <= 0.0 {
        return;
    }
    let a = Pos2::new(center.x - size * 0.45, center.y + size * 0.02);
    let b = Pos2::new(center.x - size * 0.12, center.y + size * 0.34);
    let d = Pos2::new(center.x + size * 0.48, center.y - size * 0.32);
    let t2 = ((t - 0.4) / 0.6).clamp(0.0, 1.0);
    let st = Stroke::new(stroke_w.max(1.0), color);
    if t2 <= 0.0 {
        let p1 = a + (b - a) * t1;
        painter.line_segment([a, p1], st);
    } else {
        let p2 = b + (d - b) * t2;
        painter.add(egui::Shape::line(vec![a, b, p2], st));
    }
}

/// 待办空状态三行勾选清单底板图元。
pub fn paint_checklist_icon(
    painter: &egui::Painter,
    center: Pos2,
    size: f32,
    ink: Color32,
    plate: Color32,
) {
    let rect = Rect::from_center_size(center, Vec2::splat(size));
    painter.rect_filled(rect, size * 0.26, plate);
    let sw = (size * 0.05).max(1.4);
    for dy in [-0.24_f32, 0.0, 0.24] {
        let y = center.y + dy * size;
        paint_check_icon(
            painter,
            Pos2::new(center.x - size * 0.17, y),
            size * 0.20,
            1.0,
            sw,
            ink,
        );
        painter.line_segment(
            [
                Pos2::new(center.x + size * 0.04, y),
                Pos2::new(center.x + size * 0.28, y),
            ],
            Stroke::new(sw, ink),
        );
    }
}

/// 剪贴板空状态夹板图元。
pub fn paint_clipboard_icon(
    painter: &egui::Painter,
    center: Pos2,
    size: f32,
    color: Color32,
    shade: Color32,
) {
    let u = (size / 22.0).max(0.25);
    let body = Rect::from_min_size(
        Pos2::new(center.x - 9.0 * u, center.y - 9.0 * u),
        Vec2::new(18.0 * u, 22.0 * u),
    );
    painter.rect_filled(body, 3.0 * u, shade);
    painter.rect_stroke(
        body,
        3.0 * u,
        Stroke::new((1.3 * u).max(1.0), color),
        StrokeKind::Middle,
    );
    painter.rect_filled(
        Rect::from_min_size(
            Pos2::new(center.x - 4.5 * u, center.y - 11.5 * u),
            Vec2::new(9.0 * u, 5.0 * u),
        ),
        1.6 * u,
        color,
    );
    for (i, w) in [11.0_f32, 8.0, 10.0].into_iter().enumerate() {
        painter.rect_filled(
            Rect::from_min_size(
                Pos2::new(center.x - 5.5 * u, center.y - 1.5 * u + i as f32 * 4.5 * u),
                Vec2::new(w * u, (1.4 * u).max(1.0)),
            ),
            0.7 * u,
            color,
        );
    }
}

/// 实心圆底加号按钮图标（如 `[⊕ 加一个]`）。
pub fn paint_plus_circle(
    painter: &egui::Painter,
    center: Pos2,
    r: f32,
    fill: Color32,
    ink: Color32,
    s: f32,
) {
    painter.circle_filled(center, r, fill);
    let st = Stroke::new((1.35 * s).max(1.1), ink);
    let arm = r * 0.5;
    painter.line_segment(
        [Pos2::new(center.x - arm, center.y), Pos2::new(center.x + arm, center.y)],
        st,
    );
    painter.line_segment(
        [Pos2::new(center.x, center.y - arm), Pos2::new(center.x, center.y + arm)],
        st,
    );
}

/// 斜置铅笔编辑图标（如 `[✎ 改一下]`）。
pub fn paint_pencil_icon(painter: &egui::Painter, center: Pos2, size: f32, color: Color32) {
    let s = size;
    let body = vec![
        Pos2::new(center.x - s * 0.30, center.y + s * 0.14),
        Pos2::new(center.x + s * 0.22, center.y - s * 0.38),
        Pos2::new(center.x + s * 0.40, center.y - s * 0.20),
        Pos2::new(center.x - s * 0.12, center.y + s * 0.32),
    ];
    let tip = vec![
        Pos2::new(center.x - s * 0.40, center.y + s * 0.42),
        Pos2::new(center.x - s * 0.30, center.y + s * 0.14),
        Pos2::new(center.x - s * 0.12, center.y + s * 0.32),
    ];
    painter.add(egui::Shape::convex_polygon(body, color, Stroke::NONE));
    painter.add(egui::Shape::convex_polygon(tip, color, Stroke::NONE));
}

/// 剪贴板置顶图钉图标。
pub fn paint_pin_icon(painter: &egui::Painter, center: Pos2, size: f32, color: Color32) {
    let u = (size / 10.0).max(0.25);
    painter.rect_filled(
        Rect::from_min_size(
            Pos2::new(center.x - 2.4 * u, center.y - 5.0 * u),
            Vec2::new(4.8 * u, 4.2 * u),
        ),
        1.0 * u,
        color,
    );
    painter.add(egui::Shape::convex_polygon(
        vec![
            Pos2::new(center.x - 4.2 * u, center.y - 1.2 * u),
            Pos2::new(center.x + 4.2 * u, center.y - 1.2 * u),
            Pos2::new(center.x + 2.6 * u, center.y + 1.0 * u),
            Pos2::new(center.x - 2.6 * u, center.y + 1.0 * u),
        ],
        color,
        Stroke::NONE,
    ));
    painter.line_segment(
        [
            Pos2::new(center.x, center.y + 1.0 * u),
            Pos2::new(center.x, center.y + 5.2 * u),
        ],
        Stroke::new((1.1 * u).max(1.0), color),
    );
}

/// 顶栏常驻固定斜置图钉图标（`active = 0.0` 斜置描边，`1.0` 回正实心填充）。
pub fn paint_hold_pin_icon(
    painter: &egui::Painter,
    center: Pos2,
    size: f32,
    active: f32,
    color: Color32,
) {
    let active = active.clamp(0.0, 1.0);
    let k = (size / 12.0).max(0.4);
    let angle = (1.0 - active) * 0.55;
    let (sin, cos) = angle.sin_cos();
    let pt = |x: f32, y: f32| {
        Pos2::new(
            center.x + (x * cos - y * sin) * k,
            center.y + (x * sin + y * cos) * k,
        )
    };
    let head = [
        pt(-2.7, -5.8),
        pt(2.7, -5.8),
        pt(2.0, -4.5),
        pt(2.0, -0.8),
        pt(3.9, 1.5),
        pt(-3.9, 1.5),
        pt(-2.0, -0.8),
        pt(-2.0, -4.5),
    ];
    if active > 0.01 {
        let fill = color.gamma_multiply(active);
        for quad in [[0, 1, 2, 7], [7, 2, 3, 6], [6, 3, 4, 5]] {
            painter.add(egui::Shape::convex_polygon(
                quad.map(|i| head[i]).to_vec(),
                fill,
                Stroke::NONE,
            ));
        }
    }
    let sw = (1.15 * k).max(0.95);
    let stroke = Stroke::new(sw, color);
    for i in 0..head.len() {
        painter.line_segment([head[i], head[(i + 1) % head.len()]], stroke);
    }
    let needle_start = pt(0.0, 1.5);
    let needle_tip = pt(0.0, 6.0);
    painter.line_segment([needle_start, needle_tip], stroke);
    painter.circle_filled(needle_tip, sw * 0.45, color);
}

/// 干净叉号图元。
pub fn paint_close_x(
    painter: &egui::Painter,
    center: Pos2,
    r: f32,
    stroke_w: f32,
    color: Color32,
) {
    let st = Stroke::new(stroke_w.max(1.0), color);
    painter.line_segment(
        [Pos2::new(center.x - r, center.y - r), Pos2::new(center.x + r, center.y + r)],
        st,
    );
    painter.line_segment(
        [Pos2::new(center.x - r, center.y + r), Pos2::new(center.x + r, center.y - r)],
        st,
    );
}

/// 24 类无线设备纯几何矢量图元（零 `Shape::Text`，同时适配顶栏小胶囊与展开页大圆环）。
pub fn paint_wireless_device_glyph(
    painter: &egui::Painter,
    center: Pos2,
    radius: f32,
    kind: crate::assist::bluetooth::BtDeviceKind,
    color: Color32,
) {
    use crate::assist::bluetooth::BtDeviceKind;
    let r = radius.max(3.0);
    let sw = (r * 0.16).clamp(1.05, 2.2);
    let thin_sw = (r * 0.12).clamp(0.95, 1.65);
    let st = Stroke::new(sw, color);
    let thin = Stroke::new(thin_sw, color);
    let soft = fade_alpha(color, 0.24);
    let at = |x: f32, y: f32| Pos2::new(center.x + x * r, center.y + y * r);

    match kind {
        BtDeviceKind::Headphones | BtDeviceKind::OpenEar | BtDeviceKind::Bone => {
            // 经典头戴式耳机（Lucide / SF Symbols 比例）：圆润半圆头梁 + 柔和半透明胶囊耳罩 + 内侧柔垫装饰线
            let arch_c = at(0.0, 0.06);
            let arch_r = r * 0.72;
            let cup_top_y = center.y + 0.06 * r;
            let cup_h = r * 0.56;
            let cup_w = r * 0.36;
            let mut band_pts = Vec::with_capacity(36);
            band_pts.push(Pos2::new(center.x - arch_r, cup_top_y + sw * 0.4));
            for i in 0..=32 {
                let a = PI + PI * (i as f32 / 32.0);
                band_pts.push(Pos2::new(
                    arch_c.x + arch_r * a.cos(),
                    arch_c.y + arch_r * a.sin(),
                ));
            }
            band_pts.push(Pos2::new(center.x + arch_r, cup_top_y + sw * 0.4));
            painter.add(egui::Shape::line(band_pts, st));
            if r >= 11.0 {
                stroke_arc(
                    painter,
                    arch_c,
                    arch_r - sw * 0.95,
                    PI + 0.50,
                    TAU - 0.50,
                    (thin_sw * 0.75).max(0.95),
                    fade_alpha(color, 0.34),
                );
            }
            let big_r = (r * 0.15).round().clamp(1.0, 6.0) as u8;
            let cush_w = (r * 0.085).clamp(0.85, 1.45);
            for side in [-1.0_f32, 1.0] {
                // 头梁外缘与耳罩外侧描边零缝对齐，无缝衔接耳罩外脊
                let (min_x, max_x, cr) = if side < 0.0 {
                    let lx = center.x - arch_r - sw * 0.5;
                    (
                        lx,
                        lx + cup_w,
                        egui::CornerRadius {
                            nw: 0,
                            ne: big_r,
                            se: big_r,
                            sw: big_r,
                        },
                    )
                } else {
                    let rx = center.x + arch_r + sw * 0.5;
                    (
                        rx - cup_w,
                        rx,
                        egui::CornerRadius {
                            nw: big_r,
                            ne: 0,
                            se: big_r,
                            sw: big_r,
                        },
                    )
                };
                let cup = Rect::from_min_max(
                    Pos2::new(min_x, cup_top_y),
                    Pos2::new(max_x, cup_top_y + cup_h),
                );
                painter.rect_filled(cup.shrink(sw * 0.35), cr, soft);
                painter.rect_stroke(cup, cr, st, StrokeKind::Inside);

                // 耳罩内侧柔垫装饰条（清晰凸显耳罩层次，大小尺寸均利落）
                let inner_edge_x = if side < 0.0 { max_x } else { min_x };
                let cush_cx = inner_edge_x - side * (cush_w * 0.95);
                let cush = Rect::from_center_size(
                    Pos2::new(cush_cx, cup.center().y),
                    Vec2::new(cush_w, cup_h * 0.58),
                );
                painter.rect_filled(cush, cush_w * 0.5, fade_alpha(color, 0.52));
            }
        }
        BtDeviceKind::EarbudsStem | BtDeviceKind::EarbudsStemTips => {
            // 单只柄式无线耳塞（AirPods / AirPods Pro）：统一描边 + 半透明柔填美学
            let has_tips = kind == BtDeviceKind::EarbudsStemTips;
            let shift_x = if has_tips { 0.12 } else { 0.0 };
            let hx0 = center.x + (-0.46 + shift_x) * r;
            let hx1 = center.x + (0.40 + shift_x) * r;
            let hy0 = center.y - 0.70 * r;
            let hy1 = center.y + 0.02 * r;
            let head_cy = (hy0 + hy1) * 0.5;
            let hr = (hy1 - hy0) * 0.5;
            let tr = r * 0.28;
            let sx0 = hx1 - r * 0.30;
            let sy1 = center.y + 0.72 * r;
            let sr = (hx1 - sx0) * 0.5;
            let neck_r = r * 0.08;

            // 半透明柔填（头部与耳柄严格以 y = hy1 分界，零叠色）
            let mut head_fill = Vec::with_capacity(20);
            for i in 0..=10 {
                let a = FRAC_PI_2 + PI * (i as f32 / 10.0);
                head_fill.push(Pos2::new(hx0 + hr + hr * a.cos(), head_cy + hr * a.sin()));
            }
            for i in 0..=6 {
                let a = 1.5 * PI + FRAC_PI_2 * (i as f32 / 6.0);
                head_fill.push(Pos2::new(hx1 - tr + tr * a.cos(), hy0 + tr + tr * a.sin()));
            }
            head_fill.push(Pos2::new(hx1, hy1));
            painter.add(egui::Shape::convex_polygon(head_fill, soft, Stroke::NONE));

            let mut stem_fill = Vec::with_capacity(14);
            stem_fill.push(Pos2::new(sx0, hy1));
            stem_fill.push(Pos2::new(hx1, hy1));
            for i in 0..=10 {
                let a = PI * (i as f32 / 10.0);
                stem_fill.push(Pos2::new(sx0 + sr + sr * a.cos(), sy1 - sr + sr * a.sin()));
            }
            painter.add(egui::Shape::convex_polygon(stem_fill, soft, Stroke::NONE));

            // 一体连续外轮廓描边（无颈部交叉线）
            let mut outline = Vec::with_capacity(38);
            for i in 0..=10 {
                let a = FRAC_PI_2 + PI * (i as f32 / 10.0);
                outline.push(Pos2::new(hx0 + hr + hr * a.cos(), head_cy + hr * a.sin()));
            }
            for i in 0..=6 {
                let a = 1.5 * PI + FRAC_PI_2 * (i as f32 / 6.0);
                outline.push(Pos2::new(hx1 - tr + tr * a.cos(), hy0 + tr + tr * a.sin()));
            }
            for i in 0..=10 {
                let a = PI * (i as f32 / 10.0);
                outline.push(Pos2::new(sx0 + sr + sr * a.cos(), sy1 - sr + sr * a.sin()));
            }
            for i in 0..=5 {
                let a = -FRAC_PI_2 * (i as f32 / 5.0);
                outline.push(Pos2::new(
                    sx0 - neck_r + neck_r * a.cos(),
                    hy1 + neck_r + neck_r * a.sin(),
                ));
            }
            painter.add(egui::Shape::closed_line(outline, st));

            // 声学网孔点缀与 Pro 硅胶耳套
            let vent = Rect::from_center_size(
                Pos2::new(hx0 + r * 0.28, head_cy),
                Vec2::new((r * 0.11).max(1.05), (r * 0.24).max(1.7)),
            );
            painter.rect_filled(vent, (r * 0.055).max(0.5), color);
            if r >= 11.0 {
                painter.line_segment(
                    [
                        Pos2::new(sx0 + sr, hy1 + r * 0.18),
                        Pos2::new(sx0 + sr, hy1 + r * 0.44),
                    ],
                    Stroke::new((thin_sw * 0.72).max(0.9), fade_alpha(color, 0.48)),
                );
            }
            if has_tips {
                let tip_w = (r * 0.25).max(1.5);
                let tip_h = r * 0.50;
                let tip = Rect::from_min_max(
                    Pos2::new(hx0 - sw * 0.45 - tip_w, head_cy - tip_h * 0.5),
                    Pos2::new(hx0 - sw * 0.45, head_cy + tip_h * 0.5),
                );
                let tip_rad = tip_w * 0.48;
                painter.rect_filled(tip.shrink(thin_sw * 0.3), tip_rad, soft);
                painter.rect_stroke(tip, tip_rad, thin, StrokeKind::Inside);
            }
        }
        BtDeviceKind::Earbuds => {
            // 豆式真无线耳塞（Galaxy Buds / Sony WF）：统一描边 + 半透明柔填流线豆体 + 左上声学圆帽 + 触控高光点
            let body_c = at(0.08, 0.04);
            let rx = r * 0.46;
            let ry = r * 0.62;
            let (sin_a, cos_a) = (-0.36_f32).sin_cos();
            let mut bean = Vec::with_capacity(28);
            for i in 0..28 {
                let a = (i as f32 / 28.0) * TAU;
                let lx = rx * (1.0 - 0.10 * a.sin()) * a.cos();
                let ly = ry * a.sin();
                bean.push(Pos2::new(
                    body_c.x + lx * cos_a - ly * sin_a,
                    body_c.y + lx * sin_a + ly * cos_a,
                ));
            }
            // 左上声学耳帽（精准锚定豆体轮廓两点，绝不穿透内部柔填）
            let p_lo = bean[16];
            let p_hi = bean[19];
            let tip_c = Pos2::new((p_lo.x + p_hi.x) * 0.5, (p_lo.y + p_hi.y) * 0.5);
            let chord = p_hi - p_lo;
            let tip_r = (chord.length() * 0.50).max(1.1);
            let v_lo = p_lo - tip_c;
            let v_hi = p_hi - tip_c;
            let a_start = v_lo.y.atan2(v_lo.x);
            let mut a_end = v_hi.y.atan2(v_hi.x);
            while a_end <= a_start {
                a_end += TAU;
            }
            let mid_a = (a_start + a_end) * 0.5;
            let mid_pt = tip_c + Vec2::new(tip_r * mid_a.cos(), tip_r * mid_a.sin());
            let (arc_a0, arc_a1) = if mid_pt.distance_sq(body_c) >= tip_c.distance_sq(body_c) {
                (a_start, a_end)
            } else {
                (a_end, a_start + TAU)
            };
            let tip_pts: Vec<Pos2> = (0..=10)
                .map(|i| {
                    let a = arc_a0 + (arc_a1 - arc_a0) * (i as f32 / 10.0);
                    tip_c + Vec2::new(tip_r * a.cos(), tip_r * a.sin())
                })
                .collect();
            painter.add(egui::Shape::convex_polygon(tip_pts.clone(), soft, Stroke::NONE));
            painter.add(egui::Shape::line(tip_pts, thin));

            painter.add(egui::Shape::convex_polygon(bean.clone(), soft, Stroke::NONE));
            painter.add(egui::Shape::closed_line(bean, st));

            let touch_c = at(0.14, 0.04);
            painter.circle_filled(touch_c, (r * 0.125).clamp(1.05, 2.2), color);
            if r >= 10.5 {
                painter.circle_stroke(
                    touch_c,
                    r * 0.25,
                    Stroke::new((thin_sw * 0.78).max(0.9), fade_alpha(color, 0.45)),
                );
            }
        }
        BtDeviceKind::HearingAid => {
            // 助听器：单侧耳后弧 + 声学导管与耳塞 + 微声波弧
            stroke_arc(painter, at(-0.04, -0.02), r * 0.54, PI * 0.72, TAU - 0.18, sw, color);
            painter.circle_filled(at(-0.34, 0.38), (r * 0.22).max(1.5), color);
            stroke_arc(painter, at(0.18, -0.18), r * 0.42, -0.95, 0.45, thin_sw, fade_alpha(color, 0.78));
        }
        BtDeviceKind::Mouse => {
            // 无线鼠标：加宽流线机身 + 顶部左右分键缝 + 圆润实体滚轮胶囊
            let body = Rect::from_center_size(center, Vec2::new(r * 1.26, r * 1.72));
            let rad = r * 0.62;
            painter.rect_filled(body.shrink(sw * 0.35), rad, soft);
            painter.rect_stroke(body, rad, st, StrokeKind::Inside);
            painter.line_segment([at(0.0, -0.82), at(0.0, -0.10)], thin);
            if r >= 9.0 {
                painter.line_segment(
                    [at(-0.56, -0.10), at(0.56, -0.10)],
                    Stroke::new(thin_sw, fade_alpha(color, 0.48)),
                );
            }
            let wheel = Rect::from_center_size(
                at(0.0, -0.40),
                Vec2::new((r * 0.23).max(1.55), (r * 0.42).max(2.6)),
            );
            painter.rect_filled(wheel, (r * 0.115).max(0.75), color);
        }
        BtDeviceKind::Keyboard => {
            // 无线键盘：宽圆角底盘 + 两排实体圆角键帽（小尺寸自适应 3 列、大尺寸 4 列）+ 底部空格胶囊
            let body = Rect::from_center_size(center, Vec2::new(r * 1.70, r * 1.12));
            let rad = r * 0.22;
            painter.rect_filled(body.shrink(sw * 0.35), rad, soft);
            painter.rect_stroke(body, rad, st, StrokeKind::Inside);
            let cols: &[f32] = if r < 8.5 {
                &[-0.44, 0.0, 0.44]
            } else {
                &[-0.51, -0.17, 0.17, 0.51]
            };
            let key_w = if r < 8.5 {
                (r * 0.26).max(1.55)
            } else {
                (r * 0.23).max(1.6)
            };
            let key_h = (r * 0.17).max(1.25);
            let key_rad = (r * 0.055).max(0.4);
            for row_y in [-0.23_f32, 0.02] {
                for &col_x in cols {
                    let key = Rect::from_center_size(at(col_x, row_y), Vec2::new(key_w, key_h));
                    painter.rect_filled(key, key_rad, color);
                }
            }
            let spacebar = Rect::from_center_size(
                at(0.0, 0.28),
                Vec2::new(r * 0.90, (r * 0.15).max(1.25)),
            );
            painter.rect_filled(spacebar, (r * 0.075).max(0.5), color);
        }
        BtDeviceKind::Trackpad => {
            // 无线触控板：圆角方板 + 底部按压区分割线
            let body = Rect::from_center_size(center, Vec2::new(r * 1.50, r * 1.16));
            let rad = r * 0.18;
            painter.rect_filled(body.shrink(sw * 0.35), rad, soft);
            painter.rect_stroke(body, rad, st, StrokeKind::Inside);
            painter.line_segment([at(-0.66, 0.22), at(0.66, 0.22)], thin);
            painter.line_segment([at(0.0, 0.22), at(0.0, 0.52)], thin);
        }
        BtDeviceKind::Pen | BtDeviceKind::Presenter => {
            // 手写笔 / 翻页笔：45° 斜向笔身 + 笔尖（翻页笔右上发射光点）
            let shaft = vec![
                at(0.38, -0.56),
                at(0.56, -0.38),
                at(-0.22, 0.40),
                at(-0.40, 0.22),
            ];
            painter.add(egui::Shape::convex_polygon(shaft, color, Stroke::NONE));
            let nib = vec![at(-0.40, 0.22), at(-0.22, 0.40), at(-0.62, 0.62)];
            painter.add(egui::Shape::convex_polygon(nib, color, Stroke::NONE));
            if kind == BtDeviceKind::Presenter {
                painter.circle_filled(at(0.62, -0.62), (r * 0.12).max(1.05), color);
            }
        }
        BtDeviceKind::Speaker => {
            // 蓝牙音箱：立式圆角箱体 + 上高音点 + 下低音圆环
            let body = Rect::from_center_size(center, Vec2::new(r * 1.08, r * 1.54));
            let rad = r * 0.22;
            painter.rect_filled(body.shrink(sw * 0.35), rad, soft);
            painter.rect_stroke(body, rad, st, StrokeKind::Inside);
            painter.circle_filled(at(0.0, -0.36), (r * 0.13).max(1.1), color);
            painter.circle_stroke(at(0.0, 0.22), r * 0.28, thin);
            painter.circle_filled(at(0.0, 0.22), (r * 0.095).max(0.95), color);
        }
        BtDeviceKind::Mic => {
            // 无线麦克风：胶囊麦头 + U 形支架 + 底座
            let cap = Rect::from_center_size(at(0.0, -0.24), Vec2::new(r * 0.56, r * 0.88));
            painter.rect_filled(cap, r * 0.28, color);
            stroke_arc(painter, at(0.0, -0.06), r * 0.48, 0.08, PI - 0.08, sw, color);
            painter.line_segment([at(0.0, 0.42), at(0.0, 0.70)], st);
            painter.line_segment([at(-0.34, 0.70), at(0.34, 0.70)], st);
        }
        BtDeviceKind::Gamepad => {
            // 游戏手柄：横向机身 + 十字键 + 右侧按键点
            let body = Rect::from_center_size(at(0.0, -0.02), Vec2::new(r * 1.62, r * 1.02));
            let rad = r * 0.46;
            painter.rect_filled(body.shrink(sw * 0.35), rad, soft);
            painter.rect_stroke(body, rad, st, StrokeKind::Inside);
            painter.line_segment([at(-0.48, -0.02), at(-0.18, -0.02)], st);
            painter.line_segment([at(-0.33, -0.17), at(-0.33, 0.13)], st);
            painter.circle_filled(at(0.24, 0.10), (r * 0.105).max(1.0), color);
            painter.circle_filled(at(0.46, -0.10), (r * 0.105).max(1.0), color);
        }
        BtDeviceKind::JoyCon => {
            // Switch Joy-Con：左右分离圆角长柄 + 摇杆圆点
            for side in [-1.0_f32, 1.0] {
                let half = Rect::from_center_size(
                    at(side * 0.38, 0.0),
                    Vec2::new(r * 0.54, r * 1.38),
                );
                let rad = r * 0.24;
                painter.rect_filled(half.shrink(sw * 0.35), rad, soft);
                painter.rect_stroke(half, rad, st, StrokeKind::Inside);
                let stick_y = if side < 0.0 { -0.22 } else { 0.18 };
                painter.circle_filled(at(side * 0.38, stick_y), (r * 0.13).max(1.1), color);
            }
        }
        BtDeviceKind::Watch => {
            // 智能手表：上下独立表带 + 方形圆角表盘 + 右侧表冠（表盘内不透底）
            let top_strap = Rect::from_center_size(at(0.0, -0.64), Vec2::new(r * 0.56, r * 0.34));
            let bot_strap = Rect::from_center_size(at(0.0, 0.64), Vec2::new(r * 0.56, r * 0.34));
            painter.rect_filled(top_strap, r * 0.12, fade_alpha(color, 0.65));
            painter.rect_filled(bot_strap, r * 0.12, fade_alpha(color, 0.65));
            let dial = Rect::from_center_size(center, Vec2::new(r * 0.98, r * 1.02));
            painter.rect_filled(dial.shrink(sw * 0.35), r * 0.24, soft);
            painter.rect_stroke(dial, r * 0.24, st, StrokeKind::Inside);
            painter.line_segment([at(0.58, -0.14), at(0.58, 0.14)], st);
        }
        BtDeviceKind::Band => {
            // 运动手环：细长跑道屏
            let body = Rect::from_center_size(center, Vec2::new(r * 0.66, r * 1.56));
            let rad = r * 0.32;
            painter.rect_filled(body.shrink(sw * 0.35), rad, soft);
            painter.rect_stroke(body, rad, st, StrokeKind::Inside);
            let screen = Rect::from_center_size(center, Vec2::new(r * 0.36, r * 0.86));
            painter.rect_filled(screen, r * 0.16, color);
        }
        BtDeviceKind::Health => {
            // 健康监测设备：心电脉冲折线 + 柔和圆环
            painter.circle_stroke(center, r * 0.74, thin);
            painter.add(egui::Shape::line(
                vec![
                    at(-0.56, 0.04),
                    at(-0.26, 0.04),
                    at(-0.12, -0.36),
                    at(0.08, 0.34),
                    at(0.24, -0.10),
                    at(0.56, -0.10),
                ],
                st,
            ));
        }
        BtDeviceKind::Phone => {
            // 智能手机：竖屏边框 + 顶部听筒 + 底部手势条
            let body = Rect::from_center_size(center, Vec2::new(r * 0.96, r * 1.56));
            let rad = r * 0.20;
            painter.rect_filled(body.shrink(sw * 0.35), rad, soft);
            painter.rect_stroke(body, rad, st, StrokeKind::Inside);
            painter.line_segment([at(-0.14, -0.54), at(0.14, -0.54)], thin);
            painter.line_segment([at(-0.20, 0.54), at(0.20, 0.54)], thin);
        }
        BtDeviceKind::Tablet => {
            // 平板电脑：横屏圆角框 + 右侧微点
            let body = Rect::from_center_size(center, Vec2::new(r * 1.52, r * 1.12));
            let rad = r * 0.18;
            painter.rect_filled(body.shrink(sw * 0.35), rad, soft);
            painter.rect_stroke(body, rad, st, StrokeKind::Inside);
            painter.circle_filled(at(0.56, 0.0), (r * 0.085).max(0.9), color);
        }
        BtDeviceKind::Remote => {
            // 遥控器：竖向机身 + 方向圆环 + 双按键点
            let body = Rect::from_center_size(center, Vec2::new(r * 0.78, r * 1.56));
            let rad = r * 0.22;
            painter.rect_filled(body.shrink(sw * 0.35), rad, soft);
            painter.rect_stroke(body, rad, st, StrokeKind::Inside);
            painter.circle_stroke(at(0.0, -0.26), r * 0.19, thin);
            painter.circle_filled(at(-0.15, 0.26), (r * 0.09).max(0.9), color);
            painter.circle_filled(at(0.15, 0.26), (r * 0.09).max(0.9), color);
        }
        BtDeviceKind::Receiver24G => {
            // 2.4GHz USB 无线接收器：金属插头 + 描边机身 + 清晰无线波纹（明暗主题均高对比）
            let plug = Rect::from_center_size(at(0.0, -0.44), Vec2::new(r * 0.62, r * 0.44));
            painter.rect_stroke(plug, r * 0.08, thin, StrokeKind::Inside);
            let body = Rect::from_center_size(at(0.0, 0.22), Vec2::new(r * 0.88, r * 0.94));
            painter.rect_filled(body.shrink(sw * 0.35), r * 0.20, soft);
            painter.rect_stroke(body, r * 0.20, st, StrokeKind::Inside);
            stroke_arc(painter, at(0.0, 0.38), r * 0.34, -2.32, -0.82, thin_sw, color);
            painter.circle_filled(at(0.0, 0.40), (r * 0.09).max(0.9), color);
        }
        BtDeviceKind::Other => {
            // 通用蓝牙符文（纯矢量折线，零字体依赖）
            painter.add(egui::Shape::line(
                vec![
                    at(-0.34, -0.34),
                    at(0.36, 0.32),
                    at(0.0, 0.68),
                    at(0.0, -0.68),
                    at(0.36, -0.32),
                    at(-0.34, 0.34),
                ],
                st,
            ));
        }
    }
}

fn paint_mini_bell_glyph(painter: &egui::Painter, center: Pos2, u: f32, color: Color32) {
    let mut pts = Vec::with_capacity(29);
    for i in 0..=24 {
        let a = PI + PI * (i as f32 / 24.0);
        pts.push(Pos2::new(
            center.x + 3.4 * u * a.cos(),
            center.y - 0.6 * u + 3.4 * u * a.sin(),
        ));
    }
    pts.push(Pos2::new(center.x + 3.6 * u, center.y + 2.4 * u));
    pts.push(Pos2::new(center.x + 4.6 * u, center.y + 3.2 * u));
    pts.push(Pos2::new(center.x - 4.6 * u, center.y + 3.2 * u));
    pts.push(Pos2::new(center.x - 3.6 * u, center.y + 2.4 * u));
    painter.add(egui::Shape::convex_polygon(pts, color, Stroke::NONE));
    painter.circle_filled(Pos2::new(center.x, center.y + 4.6 * u), (1.2 * u).max(0.8), color);
}

/// 饮水/久坐右上角 `38×20 * s` iOS 胶囊提醒开关（白圆滑块内嵌精致矢量小铃铛）。
pub fn paint_ios_bell_switch(
    ui: &mut egui::Ui,
    id_salt: impl std::hash::Hash,
    on: bool,
    accent: Color32,
    s: f32,
) -> Response {
    let id = ui.make_persistent_id(id_salt);
    let size = Vec2::new(38.0 * s, 20.0 * s);
    let (hit_rect, resp) = ui.allocate_exact_size(size, Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Checkbox, true, on, "提醒开关"));

    let ctx = ui.ctx();
    let on_t = ctx.animate_bool_with_time(id.with("on"), on, 0.18);
    let hover_t = ctx.animate_bool_with_time(id.with("hv"), resp.hovered(), 0.12);

    let skin = active_desktop_skin(ctx);
    let off_track = if skin.is_dark && !crate::ui::theme::is_custom_theme_active(ctx) {
        rgb(58, 58, 62)
    } else {
        mix_rgb(skin.surface, skin.text_primary, 0.20)
    };
    let track_base = mix_rgb(off_track, accent, on_t);
    let track_fill = mix_rgb(track_base, Color32::WHITE, hover_t * 0.08);
    let track_rect = Rect::from_center_size(hit_rect.center(), Vec2::new(34.0 * s, 20.0 * s));

    let painter = ui.painter();
    painter.rect_filled(track_rect, 10.0 * s, track_fill);

    let kx = track_rect.left() + (10.0 + 14.0 * on_t) * s;
    let ky = track_rect.center().y;
    painter.circle_filled(Pos2::new(kx, ky), 8.0 * s, Color32::WHITE);

    let bell_ink = ensure_contrast_over(
        mix_rgb(Color32::from_gray(105), accent, on_t), Color32::WHITE, 3.0,
    );
    paint_mini_bell_glyph(painter, Pos2::new(kx, ky), 0.90 * s, bell_ink);

    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// 通用进度圆环（兼容 360° 专注呼吸柔光渐变环与 276° 底部开口圆头饮水/久坐环）。
#[allow(clippy::too_many_arguments)]
pub fn paint_progress_ring(
    painter: &egui::Painter,
    center: Pos2,
    radius: f32,
    stroke_w: f32,
    start_angle: f32,
    sweep_max: f32,
    frac: f32,
    track_col: Color32,
    col_start: Color32,
    col_end: Color32,
    glow_alpha: f32,
) {
    if radius <= 1.0 || stroke_w <= 0.2 {
        return;
    }
    let f = frac.clamp(0.0, 1.0);
    let is_full_circle = sweep_max >= TAU - 0.02;

    if glow_alpha > 0.004 {
        paint_radial_glow(
            painter,
            center,
            radius * 1.5,
            fade_alpha(col_end, glow_alpha.clamp(0.0, 1.0)),
        );
    }

    if is_full_circle {
        if f >= 0.998 {
            // 满格环不画底轨，杜绝深色底轨抗锯齿羽化从彩环外缘透出灰黑边
            if col_start == col_end {
                stroke_full_circle(painter, center, radius, stroke_w, col_start);
            } else {
                let steps = 128usize;
                let mut prev = Pos2::new(
                    center.x + radius * start_angle.cos(),
                    center.y + radius * start_angle.sin(),
                );
                for i in 1..=steps {
                    let a = start_angle + TAU * (i as f32 / steps as f32);
                    let next = Pos2::new(center.x + radius * a.cos(), center.y + radius * a.sin());
                    let grad_t = (((prev.y + next.y) * 0.5 - (center.y - radius)) / (2.0 * radius))
                        .clamp(0.0, 1.0);
                    painter.line_segment(
                        [prev, next],
                        Stroke::new(stroke_w, lerp_rgba(col_start, col_end, grad_t)),
                    );
                    prev = next;
                }
            }
            return;
        }
        if f <= 0.002 {
            stroke_full_circle(painter, center, radius, stroke_w, track_col);
            return;
        }
        let sweep = sweep_max * f;
        // 仅绘制未填充剩余弧段的底轨，彩环下方零底轨叠加，彻底消除外圈灰边
        stroke_arc(
            painter,
            center,
            radius,
            start_angle + sweep,
            start_angle + TAU,
            stroke_w,
            track_col,
        );
        let p_start = Pos2::new(
            center.x + radius * start_angle.cos(),
            center.y + radius * start_angle.sin(),
        );
        let p_end = Pos2::new(
            center.x + radius * (start_angle + sweep).cos(),
            center.y + radius * (start_angle + sweep).sin(),
        );
        if col_start == col_end {
            stroke_arc(
                painter,
                center,
                radius,
                start_angle,
                start_angle + sweep,
                stroke_w,
                col_start,
            );
            painter.circle_filled(p_start, stroke_w * 0.5, col_start);
            painter.circle_filled(p_end, stroke_w * 0.5, col_start);
        } else {
            let steps = (128.0 * (sweep / TAU)).ceil().max(24.0) as usize;
            let mut prev = p_start;
            painter.circle_filled(prev, stroke_w * 0.5, col_start);
            for i in 1..=steps {
                let u = i as f32 / steps as f32;
                let a = start_angle + sweep * u;
                let next = Pos2::new(center.x + radius * a.cos(), center.y + radius * a.sin());
                let grad_t = (((prev.y + next.y) * 0.5 - (center.y - radius)) / (2.0 * radius))
                    .clamp(0.0, 1.0);
                painter.line_segment(
                    [prev, next],
                    Stroke::new(stroke_w, lerp_rgba(col_start, col_end, grad_t)),
                );
                prev = next;
            }
            let end_t = ((prev.y - (center.y - radius)) / (2.0 * radius)).clamp(0.0, 1.0);
            painter.circle_filled(prev, stroke_w * 0.5, lerp_rgba(col_start, col_end, end_t));
        }
        return;
    }

    stroke_arc(
        painter,
        center,
        radius,
        start_angle,
        start_angle + sweep_max,
        stroke_w,
        track_col,
    );
    let p0 = Pos2::new(
        center.x + radius * start_angle.cos(),
        center.y + radius * start_angle.sin(),
    );
    let end_track = start_angle + sweep_max;
    let p1 = Pos2::new(
        center.x + radius * end_track.cos(),
        center.y + radius * end_track.sin(),
    );
    painter.circle_filled(p0, stroke_w * 0.5, track_col);
    painter.circle_filled(p1, stroke_w * 0.5, track_col);
    // 饮水/久坐环即使 0% 也在起点留一颗亮珠标记起跑点
    painter.circle_filled(p0, stroke_w * 0.55, col_start);

    if f > 0.002 {
        let sweep = sweep_max * f;
        let steps = (128.0 * (sweep / TAU)).ceil().max(24.0) as usize;
        let mut prev = p0;
        for i in 1..=steps {
            let u = i as f32 / steps as f32;
            let a = start_angle + sweep * u;
            let next = Pos2::new(center.x + radius * a.cos(), center.y + radius * a.sin());
            painter.line_segment([prev, next], Stroke::new(stroke_w, lerp_rgba(col_start, col_end, u)));
            prev = next;
        }
        painter.circle_filled(prev, stroke_w * 0.5, col_end);
    }
}

// ==================== 4. 体积感分层气象插画图元（三档尺寸 + 深浅/玻璃皮肤自适应） ====================

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum WeatherKind {
    Sun,
    Moon,
    Partly,
    PartlyNight,
    Cloud,
    Fog,
    Drizzle,
    Rain { heavy: bool },
    ShowerDay,
    ShowerNight,
    Snow,
    Thunder,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum WeatherTier {
    /// `< 20.0`（15–18.5pt 胶囊与 7 日预报）：强识别度轮廓、高对比与清晰浅底分离，零杂乱细节
    Micro,
    /// `20.0..34.0`（22–28pt 日照轨迹与空状态插画）：分层渐变、柔光与精炼体积感
    Mid,
    /// `>= 34.0`（50pt 天气实况主视觉）：完整日冕/月晕、多瓣体积云、高光雨滴、晶面雪花与雷云底光
    Hero,
}

#[inline]
fn classify_tier(size: f32) -> WeatherTier {
    if size < 20.0 {
        WeatherTier::Micro
    } else if size < 34.0 {
        WeatherTier::Mid
    } else {
        WeatherTier::Hero
    }
}

fn classify_wmo(wmo_code: u32, is_day: bool) -> WeatherKind {
    match wmo_code {
        0 => {
            if is_day {
                WeatherKind::Sun
            } else {
                WeatherKind::Moon
            }
        }
        1 | 2 => {
            if is_day {
                WeatherKind::Partly
            } else {
                WeatherKind::PartlyNight
            }
        }
        3 => WeatherKind::Cloud,
        45 | 48 => WeatherKind::Fog,
        51..=57 => WeatherKind::Drizzle,
        61..=64 => WeatherKind::Rain { heavy: false },
        65..=67 => WeatherKind::Rain { heavy: true },
        71..=77 | 85 | 86 => WeatherKind::Snow,
        80..=82 => {
            if is_day {
                WeatherKind::ShowerDay
            } else {
                WeatherKind::ShowerNight
            }
        }
        95..=99 => WeatherKind::Thunder,
        _ => WeatherKind::Cloud,
    }
}

#[derive(Clone, Copy)]
struct WeatherPalette {
    is_light: bool,
    sun_core: Color32,
    sun_mid: Color32,
    sun_rim: Color32,
    sun_ray: Color32,
    sun_glow: Color32,
    moon_top: Color32,
    moon_mid: Color32,
    moon_bot: Color32,
    moon_rim: Color32,
    moon_glow: Color32,
    star: Color32,
    cloud_top: Color32,
    cloud_mid: Color32,
    cloud_bot: Color32,
    cloud_rim: Color32,
    cloud_shadow: Color32,
    cloud_back_top: Color32,
    cloud_back_bot: Color32,
    rain_cloud_top: Color32,
    rain_cloud_mid: Color32,
    rain_cloud_bot: Color32,
    heavy_cloud_top: Color32,
    heavy_cloud_mid: Color32,
    heavy_cloud_bot: Color32,
    storm_top: Color32,
    storm_mid: Color32,
    storm_bot: Color32,
    fog_cloud_top: Color32,
    fog_cloud_bot: Color32,
    fog_ribbon: Color32,
    frost_cloud_top: Color32,
    frost_cloud_bot: Color32,
    rain_body: Color32,
    rain_deep: Color32,
    rain_spec: Color32,
    drizzle_body: Color32,
    drizzle_deep: Color32,
    snow_crystal: Color32,
    snow_core: Color32,
    snow_glow: Color32,
    bolt_outer: Color32,
    bolt_mid: Color32,
    bolt_core: Color32,
    bolt_glow: Color32,
}

impl WeatherPalette {
    fn resolve(is_light_skin: bool) -> Self {
        if is_light_skin {
            // 浅色/玻璃皮肤专版：珠光暖阳、暮蓝银缘弯月（严禁橙色月亮）、通透珠光云带冷静青灰细边防融底
            Self {
                is_light: true,
                sun_core: rgb(255, 244, 184),
                sun_mid: rgb(255, 186, 36),
                sun_rim: rgb(244, 128, 18),
                sun_ray: rgb(248, 162, 24),
                sun_glow: rgb(255, 174, 38),
                moon_top: rgb(146, 166, 238),
                moon_mid: rgb(92, 114, 204),
                moon_bot: rgb(64, 82, 168),
                moon_rim: rgb(228, 236, 255),
                moon_glow: rgb(112, 134, 224),
                star: rgb(104, 124, 212),
                cloud_top: rgb(250, 253, 255),
                cloud_mid: rgb(222, 232, 246),
                cloud_bot: rgb(166, 184, 212),
                cloud_rim: Color32::from_rgba_unmultiplied(108, 132, 172, 168),
                cloud_shadow: Color32::from_rgba_unmultiplied(84, 106, 144, 72),
                cloud_back_top: rgb(186, 200, 224),
                cloud_back_bot: rgb(138, 156, 188),
                rain_cloud_top: rgb(214, 224, 240),
                rain_cloud_mid: rgb(166, 182, 210),
                rain_cloud_bot: rgb(116, 136, 170),
                heavy_cloud_top: rgb(174, 188, 214),
                heavy_cloud_mid: rgb(126, 144, 178),
                heavy_cloud_bot: rgb(84, 102, 138),
                storm_top: rgb(144, 150, 188),
                storm_mid: rgb(98, 104, 146),
                storm_bot: rgb(62, 66, 108),
                fog_cloud_top: rgb(226, 235, 246),
                fog_cloud_bot: rgb(166, 182, 206),
                fog_ribbon: rgb(118, 138, 168),
                frost_cloud_top: rgb(234, 244, 255),
                frost_cloud_bot: rgb(166, 192, 224),
                rain_body: rgb(36, 136, 246),
                rain_deep: rgb(22, 98, 208),
                rain_spec: rgb(216, 240, 255),
                drizzle_body: rgb(52, 152, 242),
                drizzle_deep: rgb(28, 112, 210),
                snow_crystal: rgb(64, 150, 232),
                snow_core: rgb(210, 238, 255),
                snow_glow: rgb(96, 174, 244),
                bolt_outer: rgb(246, 148, 12),
                bolt_mid: rgb(255, 198, 36),
                bolt_core: rgb(255, 248, 214),
                bolt_glow: rgb(255, 176, 36),
            }
        } else {
            // 深色皮肤专版：炽暖金日、珠光香槟月与暮蓝晕、明朗白玉积云、清透冰蓝雨雪与炽金雷电
            Self {
                is_light: false,
                sun_core: rgb(255, 248, 206),
                sun_mid: rgb(255, 206, 56),
                sun_rim: rgb(255, 146, 26),
                sun_ray: rgb(255, 212, 74),
                sun_glow: rgb(255, 188, 52),
                moon_top: rgb(255, 249, 224),
                moon_mid: rgb(245, 228, 168),
                moon_bot: rgb(218, 198, 144),
                moon_rim: rgb(255, 252, 238),
                moon_glow: rgb(156, 172, 255),
                star: rgb(248, 242, 210),
                cloud_top: rgb(252, 254, 255),
                cloud_mid: rgb(230, 238, 250),
                cloud_bot: rgb(174, 190, 216),
                cloud_rim: Color32::from_rgba_unmultiplied(255, 255, 255, 92),
                cloud_shadow: Color32::from_rgba_unmultiplied(18, 28, 54, 90),
                cloud_back_top: rgb(198, 210, 232),
                cloud_back_bot: rgb(138, 154, 184),
                rain_cloud_top: rgb(220, 230, 246),
                rain_cloud_mid: rgb(176, 192, 218),
                rain_cloud_bot: rgb(120, 138, 172),
                heavy_cloud_top: rgb(184, 198, 222),
                heavy_cloud_mid: rgb(134, 150, 182),
                heavy_cloud_bot: rgb(86, 102, 136),
                storm_top: rgb(164, 170, 204),
                storm_mid: rgb(112, 118, 158),
                storm_bot: rgb(68, 72, 112),
                fog_cloud_top: rgb(232, 240, 250),
                fog_cloud_bot: rgb(172, 186, 208),
                fog_ribbon: rgb(206, 218, 236),
                frost_cloud_top: rgb(238, 247, 255),
                frost_cloud_bot: rgb(174, 200, 230),
                rain_body: rgb(78, 168, 255),
                rain_deep: rgb(42, 126, 236),
                rain_spec: rgb(224, 244, 255),
                drizzle_body: rgb(112, 196, 255),
                drizzle_deep: rgb(62, 154, 242),
                snow_crystal: rgb(220, 242, 255),
                snow_core: rgb(252, 255, 255),
                snow_glow: rgb(132, 204, 255),
                bolt_outer: rgb(255, 188, 34),
                bolt_mid: rgb(255, 222, 86),
                bolt_core: rgb(255, 252, 232),
                bolt_glow: rgb(255, 196, 56),
            }
        }
    }
}

#[derive(Clone, Copy)]
struct CloudStyle {
    top: Color32,
    mid: Color32,
    bot: Color32,
    rim: Color32,
    shadow: Color32,
    bounce: Option<(Vec2, Color32)>,
    full_rim: bool,
    upper_highlight: f32,
}

impl CloudStyle {
    fn cumulus(pal: &WeatherPalette, bounce: Option<(Vec2, Color32)>) -> Self {
        Self {
            top: pal.cloud_top,
            mid: pal.cloud_mid,
            bot: pal.cloud_bot,
            rim: pal.cloud_rim,
            shadow: pal.cloud_shadow,
            bounce,
            full_rim: pal.is_light,
            upper_highlight: if pal.is_light { 0.42 } else { 0.34 },
        }
    }

    fn back_cumulus(pal: &WeatherPalette) -> Self {
        Self {
            top: pal.cloud_back_top,
            mid: lerp_rgba(pal.cloud_back_top, pal.cloud_back_bot, 0.48),
            bot: pal.cloud_back_bot,
            rim: fade_alpha(pal.cloud_rim, 0.72),
            shadow: Color32::TRANSPARENT,
            bounce: None,
            full_rim: pal.is_light,
            upper_highlight: 0.16,
        }
    }

    fn rain(pal: &WeatherPalette, heavy: bool, bounce: Option<(Vec2, Color32)>) -> Self {
        let (top, mid, bot) = if heavy {
            (pal.heavy_cloud_top, pal.heavy_cloud_mid, pal.heavy_cloud_bot)
        } else {
            (pal.rain_cloud_top, pal.rain_cloud_mid, pal.rain_cloud_bot)
        };
        Self {
            top,
            mid,
            bot,
            rim: if pal.is_light {
                Color32::from_rgba_unmultiplied(84, 106, 146, if heavy { 155 } else { 145 })
            } else {
                Color32::from_rgba_unmultiplied(236, 244, 255, if heavy { 68 } else { 84 })
            },
            shadow: pal.cloud_shadow,
            bounce,
            full_rim: pal.is_light,
            upper_highlight: if heavy { 0.18 } else { 0.26 },
        }
    }

    fn storm(pal: &WeatherPalette, flash: f32) -> Self {
        Self {
            top: pal.storm_top,
            mid: pal.storm_mid,
            bot: pal.storm_bot,
            rim: if pal.is_light {
                Color32::from_rgba_unmultiplied(64, 68, 114, 165)
            } else {
                Color32::from_rgba_unmultiplied(210, 214, 250, 74)
            },
            shadow: Color32::from_rgba_unmultiplied(20, 22, 48, 92),
            bounce: Some((Vec2::new(0.02, 0.42), fade_alpha(pal.bolt_glow, 0.44 * flash))),
            full_rim: pal.is_light,
            upper_highlight: 0.16,
        }
    }

    fn mist(pal: &WeatherPalette) -> Self {
        Self {
            top: pal.fog_cloud_top,
            mid: lerp_rgba(pal.fog_cloud_top, pal.fog_cloud_bot, 0.52),
            bot: pal.fog_cloud_bot,
            rim: if pal.is_light {
                Color32::from_rgba_unmultiplied(112, 132, 166, 145)
            } else {
                Color32::from_rgba_unmultiplied(240, 246, 255, 76)
            },
            shadow: Color32::TRANSPARENT,
            bounce: None,
            full_rim: pal.is_light,
            upper_highlight: 0.24,
        }
    }

    fn frost(pal: &WeatherPalette) -> Self {
        Self {
            top: pal.frost_cloud_top,
            mid: lerp_rgba(pal.frost_cloud_top, pal.frost_cloud_bot, 0.46),
            bot: pal.frost_cloud_bot,
            rim: if pal.is_light {
                Color32::from_rgba_unmultiplied(96, 132, 178, 155)
            } else {
                Color32::from_rgba_unmultiplied(235, 248, 255, 92)
            },
            shadow: pal.cloud_shadow,
            bounce: Some((Vec2::new(0.0, 0.40), fade_alpha(pal.snow_glow, 0.28))),
            full_rim: pal.is_light,
            upper_highlight: 0.30,
        }
    }
}

/// 渲染球面方向渐变发光盘（带 1 物理像素抗锯齿羽化外裙，零锯齿、立体感强）。
#[allow(clippy::too_many_arguments)]
fn paint_shaded_disc(
    painter: &egui::Painter,
    center: Pos2,
    radius: f32,
    core_col: Color32,
    mid_col: Color32,
    rim_col: Color32,
    segments: usize,
) {
    if radius <= 0.4 {
        return;
    }
    let n = segments.max(16);
    let aa = (0.8 / painter.ctx().pixels_per_point().max(0.5)).min(radius * 0.14);
    let focal = center + Vec2::new(-radius * 0.24, -radius * 0.24);
    let light_dir = Vec2::new(-0.62, -0.78);

    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(focal, core_col);

    for i in 0..=n {
        let a = TAU * (i as f32 / n as f32);
        let dir = Vec2::new(a.cos(), a.sin());
        let lit = (dir.dot(light_dir) * 0.5 + 0.5).clamp(0.0, 1.0);
        let inner_p = focal.lerp(center + dir * radius, 0.56);
        let outer_p = center + dir * radius;
        let feather_p = center + dir * (radius + aa);
        let inner_col = lerp_rgba(mid_col, core_col, 0.25 + 0.45 * lit);
        let outer_col = lerp_rgba(rim_col, mid_col, lit.powf(0.85));
        mesh.colored_vertex(inner_p, inner_col);
        mesh.colored_vertex(outer_p, outer_col);
        mesh.colored_vertex(feather_p, Color32::TRANSPARENT);
    }

    for i in 0..n as u32 {
        let base = 1 + i * 3;
        let next = base + 3;
        mesh.add_triangle(0, base, next);
        mesh.add_triangle(base, base + 1, next + 1);
        mesh.add_triangle(base, next + 1, next);
        mesh.add_triangle(base + 1, base + 2, next + 2);
        mesh.add_triangle(base + 1, next + 2, next + 1);
    }
    painter.add(egui::Shape::mesh(mesh));
}

/// 柔和的渐变圆头渐细太阳光芒。
#[allow(clippy::too_many_arguments)]
fn paint_tapered_ray(
    painter: &egui::Painter,
    center: Pos2,
    angle: f32,
    r0: f32,
    r1: f32,
    half_w0: f32,
    half_w1: f32,
    col0: Color32,
    col1: Color32,
) {
    let dir = Vec2::new(angle.cos(), angle.sin());
    let perp = Vec2::new(-dir.y, dir.x);
    let p0 = center + dir * r0;
    let p1 = center + dir * r1;

    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(p0 - perp * half_w0, col0);
    mesh.colored_vertex(p0 + perp * half_w0, col0);
    mesh.colored_vertex(p1 + perp * half_w1, col1);
    mesh.colored_vertex(p1 - perp * half_w1, col1);
    // 末端圆润微尖收口，避免生硬方头
    mesh.colored_vertex(p1 + dir * (half_w1 * 0.95), fade_alpha(col1, 0.85));
    mesh.colored_vertex(p0 - dir * (half_w0 * 0.75), col0);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    mesh.add_triangle(3, 2, 4);
    mesh.add_triangle(0, 5, 1);
    painter.add(egui::Shape::mesh(mesh));
}

fn paint_sun_part(
    painter: &egui::Painter,
    c: Pos2,
    s: f32,
    spin: f32,
    tier: WeatherTier,
    pal: &WeatherPalette,
    show_rays: bool,
) {
    let breathe = 1.0 + 0.03 * (spin * 3.5).sin();
    match tier {
        WeatherTier::Hero => {
            paint_radial_glow(
                painter,
                c,
                s * 1.18 * breathe,
                fade_alpha(pal.sun_glow, if pal.is_light { 0.22 } else { 0.28 }),
            );
            paint_radial_glow(
                painter,
                c,
                s * 0.78,
                fade_alpha(pal.sun_core, if pal.is_light { 0.24 } else { 0.30 }),
            );
        }
        WeatherTier::Mid => {
            paint_radial_glow(
                painter,
                c,
                s * 1.15 * breathe,
                fade_alpha(pal.sun_glow, if pal.is_light { 0.18 } else { 0.24 }),
            );
        }
        WeatherTier::Micro => {
            if show_rays {
                paint_radial_glow(
                    painter,
                    c,
                    s * 1.04,
                    fade_alpha(pal.sun_glow, if pal.is_light { 0.14 } else { 0.18 }),
                );
            }
        }
    }

    if show_rays {
        let ray_count = 8usize;
        let base_hw = match tier {
            WeatherTier::Hero => (s * 0.072).clamp(1.2, 2.2),
            WeatherTier::Mid => (s * 0.082).clamp(1.0, 1.8),
            WeatherTier::Micro => (s * 0.095).clamp(0.75, 1.3),
        };
        for i in 0..ray_count {
            let a = spin + i as f32 * TAU / ray_count as f32;
            let primary = i % 2 == 0;
            let (r0, r1) = match (tier, primary) {
                (WeatherTier::Micro, true) => (0.64, 0.94),
                (WeatherTier::Micro, false) => (0.64, 0.85),
                (_, true) => (0.63, 0.96),
                (_, false) => (0.65, 0.86),
            };
            let tip_alpha = if tier == WeatherTier::Micro { 0.92 } else { 0.76 };
            paint_tapered_ray(
                painter,
                c,
                a,
                s * r0,
                s * r1,
                base_hw * if primary { 1.0 } else { 0.86 },
                base_hw * 0.44,
                pal.sun_ray,
                fade_alpha(pal.sun_rim, tip_alpha),
            );
        }
    }

    let orb_r = if show_rays { s * 0.50 } else { s * 0.66 };
    let segs = match tier {
        WeatherTier::Hero => 48,
        WeatherTier::Mid => 36,
        WeatherTier::Micro => 24,
    };
    paint_shaded_disc(painter, c, orb_r, pal.sun_core, pal.sun_mid, pal.sun_rim, segs);

    if tier != WeatherTier::Micro {
        paint_radial_glow(
            painter,
            c + Vec2::new(-orb_r * 0.28, -orb_r * 0.28),
            orb_r * 0.56,
            Color32::from_white_alpha(if pal.is_light { 96 } else { 118 }),
        );
    }
}

/// 绘制体积渐变弯月（带自然仰角与珠光/银蓝边缘提亮）。
fn paint_sculpted_crescent(
    painter: &egui::Painter,
    c: Pos2,
    s: f32,
    tier: WeatherTier,
    pal: &WeatherPalette,
) {
    let (outer, inner, offset) = (0.64 * s, 0.56 * s, 0.31 * s);
    let x = (offset * offset + outer * outer - inner * inner) / (2.0 * offset.max(1e-3));
    let y = (outer * outer - x * x).max(0.0).sqrt();
    let (outer_top, inner_top) = (y.atan2(x), y.atan2(x - offset));
    let tilt = -0.34_f32;
    let (cos_t, sin_t) = (tilt.cos(), tilt.sin());
    let rot = |dx: f32, dy: f32| Pos2::new(c.x + dx * cos_t - dy * sin_t, c.y + dx * sin_t + dy * cos_t);

    let steps = match tier {
        WeatherTier::Hero => 48u32,
        WeatherTier::Mid => 36u32,
        WeatherTier::Micro => 26u32,
    };
    let mut mesh = egui::Mesh::default();
    let mut outer_arc = Vec::with_capacity(steps as usize + 1);
    let mut inner_arc = Vec::with_capacity(steps as usize + 1);

    for i in 0..=steps {
        let t = i as f32 / steps as f32;
        let a = outer_top + (TAU - 2.0 * outer_top) * t;
        let b = inner_top + (TAU - 2.0 * inner_top) * t;
        let p_out = rot(a.cos() * outer, a.sin() * outer);
        let p_in = rot(offset + b.cos() * inner, b.sin() * inner);
        outer_arc.push(p_out);
        inner_arc.push(p_in);

        // 沿弯月背脊由上至下做柔和体积过渡，并区分外亮缘与内凹暗缘
        let vert_t = ((p_out.y - (c.y - outer)) / (2.0 * outer).max(1e-3)).clamp(0.0, 1.0);
        let col_out = if vert_t < 0.5 {
            lerp_rgba(pal.moon_top, pal.moon_mid, vert_t * 2.0)
        } else {
            lerp_rgba(pal.moon_mid, pal.moon_bot, (vert_t - 0.5) * 2.0)
        };
        let col_in = lerp_rgba(pal.moon_mid, pal.moon_bot, 0.35 + 0.55 * vert_t);

        mesh.colored_vertex(p_out, col_out);
        mesh.colored_vertex(p_in, col_in);
        if i > 0 {
            let n = i * 2;
            mesh.add_triangle(n - 2, n, n + 1);
            mesh.add_triangle(n - 2, n + 1, n - 1);
        }
    }
    painter.add(egui::Shape::mesh(mesh));

    let aa_w = (1.0 / painter.ctx().pixels_per_point().max(0.5)).max(0.65);
    painter.add(egui::Shape::line(outer_arc.clone(), Stroke::new(aa_w, pal.moon_mid)));
    painter.add(egui::Shape::line(inner_arc, Stroke::new(aa_w, pal.moon_bot)));

    // 外弧上半段银珠/香槟高光勾边，令浅色皮肤的暮蓝弯月同样清透立挺
    let hi_end = ((outer_arc.len() * 5) / 8).max(2).min(outer_arc.len());
    let hi_w = match tier {
        WeatherTier::Hero => (s * 0.045).clamp(0.9, 1.6),
        WeatherTier::Mid => (s * 0.05).clamp(0.8, 1.2),
        WeatherTier::Micro => 0.75,
    };
    painter.add(egui::Shape::line(
        outer_arc[..hi_end].to_vec(),
        Stroke::new(hi_w, fade_alpha(pal.moon_rim, if pal.is_light { 0.85 } else { 0.72 })),
    ));
}

/// 精致四角星芒（用于夜空弯月与夜间多云微星点缀）。
fn paint_sparkle_star(painter: &egui::Painter, c: Pos2, r: f32, color: Color32, with_glow: bool) {
    if r <= 0.4 || color.a() == 0 {
        return;
    }
    if with_glow {
        paint_radial_glow(painter, c, r * 1.45, fade_alpha(color, 0.34));
    }
    let waist = r * 0.24;
    let mut mesh = egui::Mesh::default();
    let core_col = lerp_rgba(color, Color32::WHITE, 0.35);
    mesh.colored_vertex(c, core_col);
    let ring = [
        Pos2::new(c.x, c.y - r),
        Pos2::new(c.x + waist, c.y - waist),
        Pos2::new(c.x + r, c.y),
        Pos2::new(c.x + waist, c.y + waist),
        Pos2::new(c.x, c.y + r),
        Pos2::new(c.x - waist, c.y + waist),
        Pos2::new(c.x - r, c.y),
        Pos2::new(c.x - waist, c.y - waist),
    ];
    for (idx, p) in ring.into_iter().enumerate() {
        let vc = if idx % 2 == 0 { fade_alpha(color, 0.92) } else { color };
        mesh.colored_vertex(p, vc);
    }
    for i in 0..8u32 {
        let a = 1 + i;
        let b = 1 + (i + 1) % 8;
        mesh.add_triangle(0, a, b);
    }
    painter.add(egui::Shape::mesh(mesh));
}

fn paint_moon_part(
    painter: &egui::Painter,
    c: Pos2,
    s: f32,
    time: f32,
    tier: WeatherTier,
    pal: &WeatherPalette,
    show_stars: bool,
) {
    let aura_alpha = match tier {
        WeatherTier::Hero => if pal.is_light { 0.20 } else { 0.24 },
        WeatherTier::Mid => if pal.is_light { 0.16 } else { 0.20 },
        WeatherTier::Micro => if pal.is_light { 0.10 } else { 0.14 },
    };
    paint_radial_glow(painter, c, s * 1.12, fade_alpha(pal.moon_glow, aura_alpha));
    paint_sculpted_crescent(painter, Pos2::new(c.x - s * 0.05, c.y + s * 0.02), s, tier, pal);

    if show_stars {
        let twinkle = |k: f32| 0.56 + 0.44 * (time * 2.1 + k).sin();
        match tier {
            WeatherTier::Hero => {
                paint_sparkle_star(
                    painter,
                    Pos2::new(c.x + s * 0.46, c.y - s * 0.44),
                    s * 0.18,
                    fade_alpha(pal.star, twinkle(0.0)),
                    true,
                );
                paint_sparkle_star(
                    painter,
                    Pos2::new(c.x + s * 0.68, c.y - s * 0.04),
                    s * 0.11,
                    fade_alpha(pal.star, twinkle(2.1)),
                    true,
                );
                paint_sparkle_star(
                    painter,
                    Pos2::new(c.x + s * 0.22, c.y - s * 0.66),
                    s * 0.085,
                    fade_alpha(pal.star, twinkle(4.2)),
                    false,
                );
            }
            WeatherTier::Mid => {
                paint_sparkle_star(
                    painter,
                    Pos2::new(c.x + s * 0.48, c.y - s * 0.42),
                    s * 0.17,
                    fade_alpha(pal.star, twinkle(0.0)),
                    true,
                );
                paint_sparkle_star(
                    painter,
                    Pos2::new(c.x + s * 0.68, c.y + s * 0.04),
                    s * 0.10,
                    fade_alpha(pal.star, twinkle(2.3)),
                    false,
                );
            }
            WeatherTier::Micro => {
                paint_sparkle_star(
                    painter,
                    Pos2::new(c.x + s * 0.50, c.y - s * 0.42),
                    s * 0.18,
                    fade_alpha(pal.star, 0.92),
                    false,
                );
            }
        }
    }
}

/// 求两圆（左到右排列）靠上方（较小 y）的交点，用于生成丝滑切合的 4 瓣积云轮廓。
fn circle_upper_intersection(c1: Pos2, r1: f32, c2: Pos2, r2: f32) -> Pos2 {
    let dx = c2.x - c1.x;
    let dy = c2.y - c1.y;
    let d = (dx * dx + dy * dy).sqrt().max(1e-4);
    let a = ((r1 * r1 - r2 * r2 + d * d) / (2.0 * d)).clamp(-r1, r1);
    let h = (r1 * r1 - a * a).max(0.0).sqrt();
    let mx = c1.x + a * (dx / d);
    let my = c1.y + a * (dy / d);
    let pa = Pos2::new(mx + h * (dy / d), my - h * (dx / d));
    let pb = Pos2::new(mx - h * (dy / d), my + h * (dx / d));
    if pa.y <= pb.y { pa } else { pb }
}

fn push_arc_cw(
    pts: &mut Vec<Pos2>,
    center: Pos2,
    radius: f32,
    a_start: f32,
    a_end: f32,
    steps: usize,
) {
    let mut end = a_end;
    while end <= a_start {
        end += TAU;
    }
    let n = steps.max(4);
    for i in 0..n {
        let t = i as f32 / n as f32;
        let a = a_start + (end - a_start) * t;
        pts.push(Pos2::new(center.x + radius * a.cos(), center.y + radius * a.sin()));
    }
}

/// 生成 4 瓣圆润平底积云的精确闭合顺时针外轮廓点集（围绕内部枢轴严格星形，零自交）。
fn build_cumulus_contour(c: Pos2, s: f32, tier: WeatherTier) -> (Vec<Pos2>, usize) {
    let pt = |dx: f32, dy: f32| Pos2::new(c.x + dx * s, c.y + dy * s);
    let c1 = pt(-0.56, 0.13);
    let r1 = 0.29 * s;
    let c2 = pt(-0.12, -0.18);
    let r2 = 0.44 * s;
    let c3 = pt(0.34, -0.04);
    let r3 = 0.33 * s;
    let c4 = pt(0.58, 0.15);
    let r4 = 0.27 * s;

    let q12 = circle_upper_intersection(c1, r1, c2, r2);
    let q23 = circle_upper_intersection(c2, r2, c3, r3);
    let q34 = circle_upper_intersection(c3, r3, c4, r4);

    let (arc_s, bot_s) = match tier {
        WeatherTier::Hero => (16usize, 8usize),
        WeatherTier::Mid => (12usize, 6usize),
        WeatherTier::Micro => (8usize, 4usize),
    };

    let mut pts = Vec::with_capacity(arc_s * 4 + bot_s + 2);
    push_arc_cw(&mut pts, c1, r1, FRAC_PI_2, (q12.y - c1.y).atan2(q12.x - c1.x), arc_s);
    push_arc_cw(
        &mut pts,
        c2,
        r2,
        (q12.y - c2.y).atan2(q12.x - c2.x),
        (q23.y - c2.y).atan2(q23.x - c2.x),
        arc_s + 4,
    );
    push_arc_cw(
        &mut pts,
        c3,
        r3,
        (q23.y - c3.y).atan2(q23.x - c3.x),
        (q34.y - c3.y).atan2(q34.x - c3.x),
        arc_s,
    );
    push_arc_cw(&mut pts, c4, r4, (q34.y - c4.y).atan2(q34.x - c4.x), FRAC_PI_2, arc_s);
    let upper_len = pts.len();

    let b_r = pt(0.58, 0.42);
    let b_l = pt(-0.56, 0.42);
    for i in 0..bot_s {
        let t = i as f32 / bot_s as f32;
        pts.push(b_r.lerp(b_l, t));
    }
    (pts, upper_len)
}

/// 绘制体积感多瓣积云：柔和底投影 + 顶点着色明暗过渡 + 蓬松云顶高光 + 环境反光 + 清晰边缘分离。
fn paint_volumetric_cloud(
    painter: &egui::Painter,
    c: Pos2,
    s: f32,
    tier: WeatherTier,
    style: CloudStyle,
) {
    if s <= 0.8 {
        return;
    }

    // 1. 底部柔和空间投影（Hero / Mid 档）
    if tier != WeatherTier::Micro && style.shadow.a() > 0 {
        let sh_c = Pos2::new(c.x, c.y + s * 0.44);
        let sh_rx = s * 0.78;
        let sh_ry = s * 0.16;
        let mut sh = egui::Mesh::default();
        sh.colored_vertex(sh_c, style.shadow);
        let n = 24usize;
        for i in 0..=n {
            let a = TAU * (i as f32 / n as f32);
            sh.colored_vertex(
                Pos2::new(sh_c.x + a.cos() * sh_rx, sh_c.y + a.sin() * sh_ry),
                Color32::TRANSPARENT,
            );
        }
        for i in 0..n as u32 {
            sh.add_triangle(0, 1 + i, 2 + i);
        }
        painter.add(egui::Shape::mesh(sh));
    }

    // 2. 精确 4 瓣平滑轮廓与三圈顶点渐变网格（枢轴 -> 中环 -> 外轮廓 -> 抗锯齿羽化裙）
    let (pts, upper_len) = build_cumulus_contour(c, s, tier);
    let n = pts.len();
    if n < 3 {
        return;
    }
    let pivot = Pos2::new(c.x, c.y + s * 0.16);
    let y_min = c.y - s * 0.62;
    let y_span = (s * 1.04).max(1e-3);
    let aa = (0.75 / painter.ctx().pixels_per_point().max(0.5)).min(s * 0.055);

    let shade_at = |p: Pos2| -> Color32 {
        let v = ((p.y - y_min) / y_span).clamp(0.0, 1.0);
        // 左上方轻微受光偏移，增加立体雕塑感
        let side_bias = ((p.x - c.x) / (s * 0.85).max(1e-3)).clamp(-1.0, 1.0) * 0.07;
        let u = (v + side_bias).clamp(0.0, 1.0);
        let mut col = if u < 0.54 {
            lerp_rgba(style.top, style.mid, u / 0.54)
        } else {
            lerp_rgba(style.mid, style.bot, (u - 0.54) / 0.46)
        };
        if let Some((b_dir, b_col)) = style.bounce {
            let b_center = c + b_dir * s;
            let dist = (p - b_center).length() / (s * 0.72).max(1e-3);
            let w = (1.0 - dist).clamp(0.0, 1.0).powi(2);
            if w > 0.01 {
                let strength = (b_col.a() as f32 / 255.0) * w;
                let opaque_b = Color32::from_rgb(b_col.r(), b_col.g(), b_col.b());
                col = lerp_rgba(col, opaque_b, strength.clamp(0.0, 0.75));
            }
        }
        col
    };

    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(pivot, shade_at(pivot));
    for i in 0..n {
        let p = pts[i];
        let prev = pts[(i + n - 1) % n];
        let next = pts[(i + 1) % n];
        let tang = next - prev;
        let t_len = tang.length().max(1e-4);
        // 屏幕坐标顺时针轮廓的外法线为 (tang.y, -tang.x)
        let out_n = Vec2::new(tang.y / t_len, -tang.x / t_len);
        let mid_p = pivot.lerp(p, 0.56);
        let feather_p = p + out_n * aa;

        mesh.colored_vertex(mid_p, shade_at(mid_p));
        mesh.colored_vertex(p, shade_at(p));
        mesh.colored_vertex(feather_p, Color32::TRANSPARENT);
    }
    for i in 0..n as u32 {
        let cur = 1 + i * 3;
        let nxt = 1 + ((i + 1) % n as u32) * 3;
        mesh.add_triangle(0, cur, nxt);
        mesh.add_triangle(cur, cur + 1, nxt + 1);
        mesh.add_triangle(cur, nxt + 1, nxt);
        mesh.add_triangle(cur + 1, cur + 2, nxt + 2);
        mesh.add_triangle(cur + 1, nxt + 2, nxt + 1);
    }
    painter.add(egui::Shape::mesh(mesh));

    // 3. 蓬松云瓣顶部镜面高光（Hero / Mid 档）
    if tier != WeatherTier::Micro && style.upper_highlight > 0.02 {
        let hi_a = style.upper_highlight * if tier == WeatherTier::Hero { 1.0 } else { 0.78 };
        paint_radial_glow(
            painter,
            Pos2::new(c.x - s * 0.18, c.y - s * 0.30),
            s * 0.30,
            fade_alpha(Color32::WHITE, hi_a),
        );
        paint_radial_glow(
            painter,
            Pos2::new(c.x + s * 0.31, c.y - s * 0.14),
            s * 0.21,
            fade_alpha(Color32::WHITE, hi_a * 0.75),
        );
        if tier == WeatherTier::Hero {
            paint_radial_glow(
                painter,
                Pos2::new(c.x - s * 0.54, c.y + s * 0.04),
                s * 0.17,
                fade_alpha(Color32::WHITE, hi_a * 0.55),
            );
        }
    }

    // 4. 清晰轮廓缘线：浅色/玻璃皮肤全周细描防与浅底融合，深色皮肤仅勾勒顶部柔光缘
    if style.rim.a() > 0 {
        let rim_w: f32 = match tier {
            WeatherTier::Hero => if style.full_rim { 1.05 } else { 0.95 },
            WeatherTier::Mid => if style.full_rim { 0.95 } else { 0.85 },
            WeatherTier::Micro => if style.full_rim { 0.85 } else { 0.65 },
        };
        if style.full_rim {
            painter.add(egui::Shape::closed_line(pts, Stroke::new(rim_w, style.rim)));
        } else if upper_len >= 4 {
            let start = (upper_len / 8).min(upper_len - 2);
            let end = ((upper_len * 7) / 8).max(start + 2).min(upper_len);
            painter.add(egui::Shape::line(
                pts[start..end].to_vec(),
                Stroke::new(rim_w, style.rim),
            ));
        }
    }
}

/// 倾斜光滑立体雨滴（带顶点明暗渐变与上部晶亮反光点，微缩尺寸同样清晰成滴）。
#[allow(clippy::too_many_arguments)]
fn paint_glossy_raindrop(
    painter: &egui::Painter,
    center: Pos2,
    len: f32,
    tilt: f32,
    body: Color32,
    deep: Color32,
    spec: Color32,
    alpha: f32,
    tier: WeatherTier,
) {
    if len <= 1.2 || alpha <= 0.02 {
        return;
    }
    let body = fade_alpha(body, alpha);
    let deep = fade_alpha(deep, alpha);
    let spec = fade_alpha(spec, alpha);

    let r = len * if tier == WeatherTier::Micro { 0.30 } else { 0.27 };
    let bulb_y = len * 0.5 - r;
    let tip_y = -len * 0.5;
    let d = (bulb_y - tip_y).max(r + 1e-3);
    let phi = (r / d).clamp(-1.0, 1.0).acos();
    let (cos_t, sin_t) = (tilt.cos(), tilt.sin());
    let xform = |lx: f32, ly: f32| {
        Pos2::new(center.x + lx * cos_t - ly * sin_t, center.y + lx * sin_t + ly * cos_t)
    };

    let arc_steps = match tier {
        WeatherTier::Hero => 20usize,
        WeatherTier::Mid => 16usize,
        WeatherTier::Micro => 12usize,
    };
    let mut local_pts = Vec::with_capacity(arc_steps + 6);
    let tip = Vec2::new(0.0, tip_y);
    local_pts.push(tip);
    let right_tan = Vec2::new(r * phi.sin(), bulb_y - r * phi.cos());
    local_pts.push((tip + right_tan) * 0.5);
    for i in 0..=arc_steps {
        let b = phi + (TAU - 2.0 * phi) * (i as f32 / arc_steps as f32);
        local_pts.push(Vec2::new(r * b.sin(), bulb_y - r * b.cos()));
    }
    let left_tan = Vec2::new(-r * phi.sin(), bulb_y - r * phi.cos());
    local_pts.push((left_tan + tip) * 0.5);

    let pivot = xform(0.0, bulb_y * 0.45);
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(pivot, lerp_rgba(body, spec, 0.14));
    let m = local_pts.len();
    for lp in &local_pts {
        let v = ((lp.y - tip_y) / len.max(1e-3)).clamp(0.0, 1.0);
        let side = (lp.x / r.max(1e-3)).clamp(-1.0, 1.0);
        let col = if v < 0.38 {
            lerp_rgba(lerp_rgba(body, spec, 0.24), body, v / 0.38)
        } else {
            let k = ((v - 0.38) / 0.62 * 0.72 + (side * 0.5 + 0.5) * 0.28).clamp(0.0, 1.0);
            lerp_rgba(body, deep, k)
        };
        mesh.colored_vertex(xform(lp.x, lp.y), col);
    }
    for i in 0..m as u32 {
        let cur = 1 + i;
        let nxt = 1 + (i + 1) % m as u32;
        mesh.add_triangle(0, cur, nxt);
    }
    painter.add(egui::Shape::mesh(mesh));

    // 水珠左上高光反光点（Hero / Mid 档）
    if tier != WeatherTier::Micro && len >= 4.2 {
        let hi_c = xform(-r * 0.32, bulb_y - r * 0.18);
        let hi_rx = (r * 0.22).max(0.55);
        let hi_ry = (r * 0.36).max(0.75);
        let mut hi = egui::Mesh::default();
        hi.colored_vertex(hi_c, fade_alpha(spec, 0.84));
        let hn = 12usize;
        for i in 0..=hn {
            let a = TAU * (i as f32 / hn as f32);
            let lx = a.cos() * hi_rx;
            let ly = a.sin() * hi_ry;
            hi.colored_vertex(
                Pos2::new(hi_c.x + lx * cos_t - ly * sin_t, hi_c.y + lx * sin_t + ly * cos_t),
                fade_alpha(spec, 0.12),
            );
        }
        for i in 0..hn as u32 {
            hi.add_triangle(0, 1 + i, 2 + i);
        }
        painter.add(egui::Shape::mesh(hi));
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_rain_curtain(
    painter: &egui::Painter,
    cx: f32,
    top_y: f32,
    s: f32,
    count: usize,
    drop_len: f32,
    body: Color32,
    deep: Color32,
    spec: Color32,
    time: Option<f32>,
    speed: f32,
    tier: WeatherTier,
) {
    let gap = match count {
        2 => s * 0.44,
        3 => s * 0.36,
        _ => s * 0.29,
    };
    let tilt = 0.26_f32;
    for i in 0..count {
        let base_x = cx - gap * (count as f32 - 1.0) * 0.5 + i as f32 * gap;
        let (fall, fade) = match time {
            Some(t) => {
                let k = (t * speed + i as f32 * 0.37).fract();
                let fade_in = (k / 0.18).clamp(0.0, 1.0);
                let fade_out = ((1.0 - k) / 0.28).clamp(0.0, 1.0);
                (k * s * 0.26, fade_in * fade_out)
            }
            None => {
                let stagger = if i % 2 == 1 { s * 0.11 } else { 0.0 };
                (stagger, 1.0)
            }
        };
        let x = base_x - fall * tilt.sin() * 0.85;
        let y = top_y + fall + s * drop_len * 0.45;
        paint_glossy_raindrop(
            painter,
            Pos2::new(x, y),
            s * drop_len,
            tilt,
            body,
            deep,
            spec,
            fade,
            tier,
        );
    }
}

/// 绘制两端渐隐的大气雾带（顶点网格水平与垂直双向羽化，轻盈通透，绝非三条硬杠）。
fn paint_mist_ribbon(painter: &egui::Painter, center: Pos2, width: f32, height: f32, color: Color32) {
    if width <= 1.0 || height <= 0.4 || color.a() == 0 {
        return;
    }
    const COLS: usize = 10;
    let mut mesh = egui::Mesh::default();
    for i in 0..=COLS {
        let u = i as f32 / COLS as f32;
        let x = center.x + (u - 0.5) * width;
        let env = (PI * u).sin().max(0.0).powf(0.72);
        let hh = height * 0.5 * (0.42 + 0.58 * env);
        let mid_col = fade_alpha(color, env);
        mesh.colored_vertex(Pos2::new(x, center.y - hh), Color32::TRANSPARENT);
        mesh.colored_vertex(Pos2::new(x, center.y), mid_col);
        mesh.colored_vertex(Pos2::new(x, center.y + hh), Color32::TRANSPARENT);
    }
    for i in 0..COLS as u32 {
        let a = i * 3;
        let b = (i + 1) * 3;
        mesh.add_triangle(a, b, b + 1);
        mesh.add_triangle(a, b + 1, a + 1);
        mesh.add_triangle(a + 1, b + 1, b + 2);
        mesh.add_triangle(a + 1, b + 2, a + 2);
    }
    painter.add(egui::Shape::mesh(mesh));
}

/// 绘制多棱六角树枝状雪花冰晶（中心六边形晶核 + 棱面主枝 + 清晰分叉 + 柔冰光）。
#[allow(clippy::too_many_arguments)]
fn paint_snowflake_crystal(
    painter: &egui::Painter,
    center: Pos2,
    r: f32,
    spin: f32,
    tier: WeatherTier,
    color: Color32,
    core_col: Color32,
    glow_col: Color32,
) {
    if r <= 1.0 {
        return;
    }
    if tier != WeatherTier::Micro {
        paint_radial_glow(painter, center, r * 1.40, fade_alpha(glow_col, 0.24));
    }

    let main_w = match tier {
        WeatherTier::Hero => (r * 0.145).clamp(1.1, 2.0),
        WeatherTier::Mid => (r * 0.16).clamp(1.0, 1.7),
        WeatherTier::Micro => (r * 0.24).clamp(0.95, 1.45),
    };
    let branch_w = (main_w * 0.78).max(0.8);
    let main_st = Stroke::new(main_w, color);
    let branch_st = Stroke::new(branch_w, color);

    for k in 0..6 {
        let a = spin + k as f32 * PI / 3.0 - FRAC_PI_2;
        let dir = Vec2::new(a.cos(), a.sin());
        let perp = Vec2::new(-dir.y, dir.x);
        let tip = center + dir * r;

        if tier == WeatherTier::Hero {
            // 棱面渐细冰针主轴 + 末端菱形晶尖
            let hw_base = main_w * 0.56;
            let hw_mid = main_w * 0.44;
            let p_base = center + dir * (r * 0.18);
            let p_neck = center + dir * (r * 0.84);
            let mut arm = egui::Mesh::default();
            arm.colored_vertex(p_base - perp * hw_base, color);
            arm.colored_vertex(p_base + perp * hw_base, core_col);
            arm.colored_vertex(p_neck + perp * hw_mid, core_col);
            arm.colored_vertex(p_neck - perp * hw_mid, color);
            arm.colored_vertex(tip, core_col);
            arm.add_triangle(0, 1, 2);
            arm.add_triangle(0, 2, 3);
            arm.add_triangle(3, 2, 4);
            painter.add(egui::Shape::mesh(arm));
        } else {
            painter.line_segment([center, tip], main_st);
        }

        // 主分叉 V 形树枝
        let at = if tier == WeatherTier::Micro { 0.54 } else { 0.55 };
        let b_len = if tier == WeatherTier::Micro { 0.38 } else { 0.34 };
        let b_open = 0.78_f32;
        let b_base = center + dir * (r * at);
        for side in [-1.0_f32, 1.0] {
            let ba = a + side * b_open;
            let b_tip = b_base + Vec2::new(ba.cos(), ba.sin()) * (r * b_len);
            painter.line_segment([b_base, b_tip], branch_st);
        }

        // Hero 档追加近端微晶副叉，强化雪花六瓣层次
        if tier == WeatherTier::Hero {
            let sub_base = center + dir * (r * 0.78);
            let sub_st = Stroke::new((branch_w * 0.82).max(0.75), fade_alpha(core_col, 0.92));
            for side in [-1.0_f32, 1.0] {
                let ba = a + side * 0.74;
                let sub_tip = sub_base + Vec2::new(ba.cos(), ba.sin()) * (r * 0.18);
                painter.line_segment([sub_base, sub_tip], sub_st);
            }
        }
    }

    // 六边形晶核
    let hex_r = r * match tier {
        WeatherTier::Hero => 0.28,
        WeatherTier::Mid => 0.26,
        WeatherTier::Micro => 0.27,
    };
    let hex: Vec<Pos2> = (0..6)
        .map(|k| {
            let a = spin + k as f32 * PI / 3.0;
            Pos2::new(center.x + a.cos() * hex_r, center.y + a.sin() * hex_r)
        })
        .collect();
    painter.add(egui::Shape::convex_polygon(hex, color, Stroke::NONE));

    if tier != WeatherTier::Micro {
        let inner_r = hex_r * 0.56;
        let inner_hex: Vec<Pos2> = (0..6)
            .map(|k| {
                let a = spin + k as f32 * PI / 3.0;
                Pos2::new(center.x + a.cos() * inner_r, center.y + a.sin() * inner_r)
            })
            .collect();
        painter.add(egui::Shape::convex_polygon(inner_hex, core_col, Stroke::NONE));
    }
}

/// 绘制多面立体金琥珀闪电（外缘琥珀金 + 明亮象牙白内核 + 顶部涌出闪光）。
fn paint_faceted_lightning(
    painter: &egui::Painter,
    origin: Pos2,
    s: f32,
    flash: f32,
    tier: WeatherTier,
    pal: &WeatherPalette,
) {
    let pt = |x: f32, y: f32| Pos2::new(origin.x + x * s, origin.y + y * s);
    let intensity = 0.72 + 0.28 * flash;

    // 云底溢出雷电辉光
    if tier != WeatherTier::Micro {
        paint_radial_glow(
            painter,
            pt(0.02, -0.02),
            s * 0.56,
            fade_alpha(pal.bolt_glow, (if pal.is_light { 0.30 } else { 0.42 }) * flash),
        );
    }

    let outer = fade_alpha(pal.bolt_outer, intensity);
    let mid = fade_alpha(pal.bolt_mid, intensity);
    let core = fade_alpha(pal.bolt_core, (0.82 + 0.18 * flash).min(1.0));

    // 外廓上段楔体 + 下段锐锋
    let upper_out = vec![
        pt(-0.08, -0.44),
        pt(0.32, -0.44),
        pt(0.06, 0.04),
        pt(-0.32, 0.08),
    ];
    let lower_out = vec![
        pt(-0.14, -0.06),
        pt(0.34, -0.06),
        pt(-0.18, 0.66),
    ];
    painter.add(egui::Shape::convex_polygon(upper_out, outer, Stroke::NONE));
    painter.add(egui::Shape::convex_polygon(lower_out, outer, Stroke::NONE));

    // 中层金光切面
    let upper_mid = vec![
        pt(-0.03, -0.40),
        pt(0.24, -0.40),
        pt(0.02, 0.02),
        pt(-0.23, 0.04),
    ];
    let lower_mid = vec![
        pt(-0.09, -0.03),
        pt(0.24, -0.03),
        pt(-0.15, 0.56),
    ];
    painter.add(egui::Shape::convex_polygon(upper_mid, mid, Stroke::NONE));
    painter.add(egui::Shape::convex_polygon(lower_mid, mid, Stroke::NONE));

    // 炽亮象牙白内核光芯
    if tier != WeatherTier::Micro {
        let upper_core = vec![
            pt(0.01, -0.34),
            pt(0.14, -0.34),
            pt(-0.02, 0.00),
            pt(-0.14, 0.00),
        ];
        let lower_core = vec![
            pt(-0.04, -0.01),
            pt(0.13, -0.01),
            pt(-0.11, 0.42),
        ];
        painter.add(egui::Shape::convex_polygon(upper_core, core, Stroke::NONE));
        painter.add(egui::Shape::convex_polygon(lower_core, core, Stroke::NONE));
    } else {
        painter.add(egui::Shape::convex_polygon(
            vec![pt(0.00, -0.28), pt(0.14, -0.28), pt(-0.08, 0.24)],
            core,
            Stroke::NONE,
        ));
    }
}

/// 绘制天气实况主图标背后的柔和氛围环境光晕（按天气类型与昼夜自适应冷暖基调，严格收敛在给定半径内）。
pub fn paint_weather_hero_ambient_halo(
    painter: &egui::Painter,
    center: Pos2,
    radius: f32,
    wmo_code: u32,
    is_day: bool,
    is_light_skin: bool,
) {
    if !radius.is_finite() || radius <= 2.0 || !center.x.is_finite() || !center.y.is_finite() {
        return;
    }
    let kind = classify_wmo(wmo_code, is_day);
    let pal = WeatherPalette::resolve(is_light_skin);
    let a_scale = if is_light_skin { 0.78 } else { 1.0 };

    match kind {
        WeatherKind::Sun => {
            paint_radial_glow(painter, center, radius, fade_alpha(pal.sun_glow, 0.20 * a_scale));
            paint_radial_glow(
                painter,
                center + Vec2::new(-radius * 0.12, -radius * 0.12),
                radius * 0.62,
                fade_alpha(pal.sun_core, 0.14 * a_scale),
            );
        }
        WeatherKind::Moon => {
            paint_radial_glow(painter, center, radius, fade_alpha(pal.moon_glow, 0.20 * a_scale));
        }
        WeatherKind::Partly => {
            paint_radial_glow(
                painter,
                center + Vec2::new(radius * 0.16, -radius * 0.16),
                radius * 0.80,
                fade_alpha(pal.sun_glow, 0.18 * a_scale),
            );
            paint_radial_glow(
                painter,
                center + Vec2::new(-radius * 0.12, radius * 0.14),
                radius * 0.76,
                fade_alpha(rgb(138, 178, 232), 0.12 * a_scale),
            );
        }
        WeatherKind::PartlyNight => {
            paint_radial_glow(
                painter,
                center + Vec2::new(radius * 0.14, -radius * 0.14),
                radius * 0.82,
                fade_alpha(pal.moon_glow, 0.18 * a_scale),
            );
            paint_radial_glow(
                painter,
                center + Vec2::new(-radius * 0.10, radius * 0.12),
                radius * 0.72,
                fade_alpha(rgb(122, 146, 204), 0.11 * a_scale),
            );
        }
        WeatherKind::Cloud | WeatherKind::Fog => {
            paint_radial_glow(
                painter,
                center,
                radius * 0.94,
                fade_alpha(rgb(154, 182, 220), 0.15 * a_scale),
            );
        }
        WeatherKind::Drizzle | WeatherKind::Rain { .. } => {
            paint_radial_glow(
                painter,
                center,
                radius * 0.96,
                fade_alpha(pal.rain_body, 0.17 * a_scale),
            );
        }
        WeatherKind::ShowerDay => {
            paint_radial_glow(
                painter,
                center + Vec2::new(radius * 0.16, -radius * 0.18),
                radius * 0.74,
                fade_alpha(pal.sun_glow, 0.15 * a_scale),
            );
            paint_radial_glow(
                painter,
                center + Vec2::new(-radius * 0.08, radius * 0.16),
                radius * 0.78,
                fade_alpha(pal.rain_body, 0.15 * a_scale),
            );
        }
        WeatherKind::ShowerNight => {
            paint_radial_glow(
                painter,
                center + Vec2::new(radius * 0.14, -radius * 0.16),
                radius * 0.74,
                fade_alpha(pal.moon_glow, 0.16 * a_scale),
            );
            paint_radial_glow(
                painter,
                center + Vec2::new(-radius * 0.08, radius * 0.16),
                radius * 0.78,
                fade_alpha(pal.rain_body, 0.15 * a_scale),
            );
        }
        WeatherKind::Snow => {
            paint_radial_glow(
                painter,
                center,
                radius * 0.96,
                fade_alpha(pal.snow_glow, 0.18 * a_scale),
            );
        }
        WeatherKind::Thunder => {
            paint_radial_glow(
                painter,
                center + Vec2::new(0.0, -radius * 0.08),
                radius * 0.92,
                fade_alpha(rgb(112, 102, 214), 0.19 * a_scale),
            );
            paint_radial_glow(
                painter,
                center + Vec2::new(0.0, radius * 0.20),
                radius * 0.64,
                fade_alpha(pal.bolt_glow, 0.14 * a_scale),
            );
        }
    }
}

/// 绘制静态天气插画（支持微缩胶囊/预报态、中等插画态与大尺寸实况主视觉态）。
pub fn paint_weather_illustration(
    painter: &egui::Painter,
    center: Pos2,
    size: f32,
    wmo_code: u32,
    is_day: bool,
    is_light_skin: bool,
) {
    paint_weather_illustration_animated(painter, center, size, wmo_code, is_day, is_light_skin, None);
}

/// 绘制支持环境微动效的天气插画（`time = Some(secs)` 时启用光芒微转、星光闪烁、浮云缓移与雨雪飘落）。
pub fn paint_weather_illustration_animated(
    painter: &egui::Painter,
    center: Pos2,
    size: f32,
    wmo_code: u32,
    is_day: bool,
    is_light_skin: bool,
    time: Option<f32>,
) {
    if !size.is_finite() || size <= 2.0 || !center.x.is_finite() || !center.y.is_finite() {
        return;
    }
    let kind = classify_wmo(wmo_code, is_day);
    let tier = classify_tier(size);
    let pal = WeatherPalette::resolve(is_light_skin);
    let s = size * 0.5;
    let t_val = time.unwrap_or(0.0);
    let float = time.map(|t| (t * 0.85).sin() * s * 0.032).unwrap_or(0.0);

    match kind {
        WeatherKind::Sun => {
            paint_sun_part(painter, center, s * 0.94, t_val * 0.22, tier, &pal, true);
        }
        WeatherKind::Moon => {
            paint_moon_part(
                painter,
                Pos2::new(center.x - s * 0.04, center.y),
                s * 1.04,
                t_val,
                tier,
                &pal,
                true,
            );
        }
        WeatherKind::Partly => {
            let sun_scale = if wmo_code == 1 { 0.64 } else { 0.58 };
            let sun_pos = Pos2::new(center.x + s * 0.28, center.y - s * 0.25);
            paint_sun_part(
                painter,
                sun_pos,
                s * sun_scale,
                t_val * 0.22,
                tier,
                &pal,
                tier != WeatherTier::Micro,
            );
            let bounce = Some((Vec2::new(0.46, -0.26), fade_alpha(pal.sun_mid, 0.34)));
            paint_volumetric_cloud(
                painter,
                Pos2::new(center.x - s * 0.10 + float, center.y + s * 0.22),
                s * 0.86,
                tier,
                CloudStyle::cumulus(&pal, bounce),
            );
        }
        WeatherKind::PartlyNight => {
            let moon_pos = Pos2::new(center.x + s * 0.26, center.y - s * 0.26);
            paint_moon_part(
                painter,
                moon_pos,
                s * 0.66,
                t_val,
                tier,
                &pal,
                tier != WeatherTier::Micro,
            );
            let bounce = Some((Vec2::new(0.46, -0.26), fade_alpha(pal.moon_glow, 0.30)));
            paint_volumetric_cloud(
                painter,
                Pos2::new(center.x - s * 0.10 + float, center.y + s * 0.22),
                s * 0.86,
                tier,
                CloudStyle::cumulus(&pal, bounce),
            );
        }
        WeatherKind::Cloud => {
            paint_volumetric_cloud(
                painter,
                Pos2::new(center.x + s * 0.26 - float * 0.7, center.y - s * 0.18),
                s * 0.64,
                tier,
                CloudStyle::back_cumulus(&pal),
            );
            paint_volumetric_cloud(
                painter,
                Pos2::new(center.x - s * 0.08 + float, center.y + s * 0.18),
                s * 0.88,
                tier,
                CloudStyle::cumulus(&pal, None),
            );
        }
        WeatherKind::Fog => {
            // 柔和薄雾云冠 + 错落渐隐雾带（两端羽化消散，自然空灵）
            paint_volumetric_cloud(
                painter,
                Pos2::new(center.x + float * 0.7, center.y - s * 0.24),
                s * 0.78,
                tier,
                CloudStyle::mist(&pal),
            );
            let bands: &[(f32, f32, f32, f32)] = match tier {
                WeatherTier::Hero => &[
                    (-0.08, 0.26, 1.56, 0.88),
                    (0.10, 0.50, 1.66, 0.72),
                    (-0.06, 0.74, 1.24, 0.52),
                ],
                WeatherTier::Mid => &[
                    (-0.08, 0.28, 1.54, 0.88),
                    (0.10, 0.52, 1.60, 0.70),
                    (-0.04, 0.75, 1.18, 0.50),
                ],
                WeatherTier::Micro => &[
                    (-0.06, 0.34, 1.54, 0.92),
                    (0.08, 0.64, 1.38, 0.74),
                ],
            };
            let ribbon_h = match tier {
                WeatherTier::Hero => (s * 0.20).clamp(2.4, 5.4),
                WeatherTier::Mid => (s * 0.22).clamp(2.0, 3.6),
                WeatherTier::Micro => (s * 0.26).clamp(1.8, 2.8),
            };
            for (i, &(dx, dy, w, a)) in bands.iter().enumerate() {
                let drift = time
                    .map(|t| (t * 0.65 + i as f32 * 1.55).sin() * s * 0.09)
                    .unwrap_or(0.0);
                paint_mist_ribbon(
                    painter,
                    Pos2::new(center.x + s * dx + drift, center.y + s * dy),
                    s * w,
                    ribbon_h,
                    fade_alpha(pal.fog_ribbon, a),
                );
            }
        }
        WeatherKind::Drizzle => {
            // 轻柔雾云 + 细密微斜小水珠（与饮水页单水滴截然区分）
            paint_volumetric_cloud(
                painter,
                Pos2::new(center.x + float * 0.6, center.y - s * 0.20),
                s * 0.84,
                tier,
                CloudStyle::cumulus(
                    &pal,
                    Some((Vec2::new(0.0, 0.40), fade_alpha(pal.drizzle_body, 0.20))),
                ),
            );
            let count = if tier == WeatherTier::Micro { 2 } else { 3 };
            paint_rain_curtain(
                painter,
                center.x,
                center.y + s * 0.24,
                s,
                count,
                if tier == WeatherTier::Micro { 0.34 } else { 0.31 },
                pal.drizzle_body,
                pal.drizzle_deep,
                pal.rain_spec,
                time,
                1.25,
                tier,
            );
        }
        WeatherKind::Rain { heavy } => {
            paint_volumetric_cloud(
                painter,
                Pos2::new(center.x + float * 0.6, center.y - s * 0.22),
                s * 0.86,
                tier,
                CloudStyle::rain(
                    &pal,
                    heavy,
                    Some((Vec2::new(0.0, 0.42), fade_alpha(pal.rain_body, if heavy { 0.24 } else { 0.16 }))),
                ),
            );
            let count = match (tier, heavy) {
                (WeatherTier::Micro, true) => 3,
                (WeatherTier::Micro, false) => 3,
                (_, true) => 4,
                (_, false) => 3,
            };
            let drop_len = if heavy { 0.44 } else { 0.39 };
            paint_rain_curtain(
                painter,
                center.x,
                center.y + s * 0.22,
                s,
                count,
                drop_len,
                pal.rain_body,
                pal.rain_deep,
                pal.rain_spec,
                time,
                if heavy { 2.05 } else { 1.60 },
                tier,
            );
        }
        WeatherKind::ShowerDay => {
            paint_sun_part(
                painter,
                Pos2::new(center.x + s * 0.34, center.y - s * 0.40),
                s * 0.46,
                t_val * 0.22,
                tier,
                &pal,
                tier == WeatherTier::Hero,
            );
            let bounce = Some((Vec2::new(0.46, -0.26), fade_alpha(pal.sun_mid, 0.32)));
            paint_volumetric_cloud(
                painter,
                Pos2::new(center.x - s * 0.08 + float, center.y - s * 0.14),
                s * 0.82,
                tier,
                CloudStyle::rain(&pal, false, bounce),
            );
            paint_rain_curtain(
                painter,
                center.x - s * 0.06,
                center.y + s * 0.28,
                s,
                if tier == WeatherTier::Hero { 3 } else { 2 },
                0.38,
                pal.rain_body,
                pal.rain_deep,
                pal.rain_spec,
                time,
                1.70,
                tier,
            );
        }
        WeatherKind::ShowerNight => {
            paint_moon_part(
                painter,
                Pos2::new(center.x + s * 0.32, center.y - s * 0.40),
                s * 0.50,
                t_val,
                tier,
                &pal,
                tier == WeatherTier::Hero,
            );
            let bounce = Some((Vec2::new(0.46, -0.26), fade_alpha(pal.moon_glow, 0.30)));
            paint_volumetric_cloud(
                painter,
                Pos2::new(center.x - s * 0.08 + float, center.y - s * 0.14),
                s * 0.82,
                tier,
                CloudStyle::rain(&pal, false, bounce),
            );
            paint_rain_curtain(
                painter,
                center.x - s * 0.06,
                center.y + s * 0.28,
                s,
                if tier == WeatherTier::Hero { 3 } else { 2 },
                0.38,
                pal.rain_body,
                pal.rain_deep,
                pal.rain_spec,
                time,
                1.65,
                tier,
            );
        }
        WeatherKind::Snow => {
            // 霜色积云 + 六瓣棱面结晶雪花（Hero/Mid 增配飘落小冰晶，Micro 保持高识别清晰度）
            paint_volumetric_cloud(
                painter,
                Pos2::new(center.x + float * 0.5, center.y - s * 0.24),
                s * 0.84,
                tier,
                CloudStyle::frost(&pal),
            );
            let drift = |phase: f32| {
                time.map(|t| {
                    let k = (t * 0.72 + phase).fract();
                    let sway = (t * 1.8 + phase * TAU).sin() * s * 0.06;
                    let fall = k * s * 0.16;
                    let fade = (k / 0.18).clamp(0.0, 1.0) * ((1.0 - k) / 0.25).clamp(0.0, 1.0);
                    (sway, fall, fade)
                })
                .unwrap_or((0.0, 0.0, 1.0))
            };
            match tier {
                WeatherTier::Hero => {
                    let (sw0, dy0, f0) = drift(0.0);
                    paint_snowflake_crystal(
                        painter,
                        Pos2::new(center.x + sw0, center.y + s * 0.44 + dy0 * 0.55),
                        s * 0.36,
                        t_val * 0.30,
                        tier,
                        fade_alpha(pal.snow_crystal, 0.55 + 0.45 * f0),
                        fade_alpha(pal.snow_core, 0.55 + 0.45 * f0),
                        pal.snow_glow,
                    );
                    let (sw1, dy1, f1) = drift(0.36);
                    paint_snowflake_crystal(
                        painter,
                        Pos2::new(center.x - s * 0.52 + sw1, center.y + s * 0.34 + dy1),
                        s * 0.18,
                        -t_val * 0.42 + 0.4,
                        WeatherTier::Mid,
                        fade_alpha(pal.snow_crystal, 0.85 * f1),
                        fade_alpha(pal.snow_core, 0.85 * f1),
                        pal.snow_glow,
                    );
                    let (sw2, dy2, f2) = drift(0.68);
                    paint_snowflake_crystal(
                        painter,
                        Pos2::new(center.x + s * 0.54 + sw2, center.y + s * 0.40 + dy2),
                        s * 0.16,
                        t_val * 0.38 + 0.9,
                        WeatherTier::Mid,
                        fade_alpha(pal.snow_crystal, 0.80 * f2),
                        fade_alpha(pal.snow_core, 0.80 * f2),
                        pal.snow_glow,
                    );
                }
                WeatherTier::Mid => {
                    let (sw0, dy0, f0) = drift(0.0);
                    paint_snowflake_crystal(
                        painter,
                        Pos2::new(center.x - s * 0.12 + sw0, center.y + s * 0.46 + dy0 * 0.5),
                        s * 0.34,
                        t_val * 0.30,
                        tier,
                        fade_alpha(pal.snow_crystal, 0.65 + 0.35 * f0),
                        fade_alpha(pal.snow_core, 0.65 + 0.35 * f0),
                        pal.snow_glow,
                    );
                    let (sw1, dy1, f1) = drift(0.48);
                    paint_snowflake_crystal(
                        painter,
                        Pos2::new(center.x + s * 0.44 + sw1, center.y + s * 0.38 + dy1),
                        s * 0.19,
                        -t_val * 0.38 + 0.5,
                        WeatherTier::Micro,
                        fade_alpha(pal.snow_crystal, 0.88 * f1),
                        fade_alpha(pal.snow_core, 0.88 * f1),
                        pal.snow_glow,
                    );
                }
                WeatherTier::Micro => {
                    paint_snowflake_crystal(
                        painter,
                        Pos2::new(center.x, center.y + s * 0.46),
                        s * 0.38,
                        t_val * 0.25,
                        tier,
                        pal.snow_crystal,
                        pal.snow_core,
                        pal.snow_glow,
                    );
                }
            }
        }
        WeatherKind::Thunder => {
            let flash = time
                .map(|t| {
                    let k = (t * 0.48).fract();
                    if k < 0.06 || (0.10..0.14).contains(&k) {
                        1.0
                    } else {
                        0.66
                    }
                })
                .unwrap_or(0.95);

            // 深紫灰雷暴云（带云底暖金电光漫反射）
            paint_volumetric_cloud(
                painter,
                Pos2::new(center.x + float * 0.4, center.y - s * 0.22),
                s * 0.86,
                tier,
                CloudStyle::storm(&pal, flash),
            );

            // Hero / Mid 档在闪电两侧衬托细微斜雨丝，氛围更完整
            if tier != WeatherTier::Micro {
                for (i, side) in [-1.0_f32, 1.0].into_iter().enumerate() {
                    let (fall, fade) = match time {
                        Some(t) => {
                            let k = (t * 1.9 + i as f32 * 0.52).fract();
                            (k * s * 0.22, (k / 0.18).clamp(0.0, 1.0) * ((1.0 - k) / 0.28).clamp(0.0, 1.0))
                        }
                        None => (if i == 1 { s * 0.08 } else { 0.0 }, 0.86),
                    };
                    paint_glossy_raindrop(
                        painter,
                        Pos2::new(center.x + side * s * 0.46 - fall * 0.22, center.y + s * 0.42 + fall),
                        s * 0.30,
                        0.26,
                        pal.rain_body,
                        pal.rain_deep,
                        pal.rain_spec,
                        fade * 0.88,
                        tier,
                    );
                }
            }

            // 锐利多面金琥珀闪电（由雷云底部劈出，绝不与孤立充电图标混淆）
            paint_faceted_lightning(
                painter,
                Pos2::new(center.x + s * 0.02, center.y + s * 0.36),
                s * 0.78,
                flash,
                tier,
                &pal,
            );
        }
    }
}

// ==================== 5. 流彩云境 FluidCloud 状态机与抗锯齿着色网格 ====================

const TINT_FADE_SECS: f64 = 0.45;
const GLOW_RX: f32 = 152.0;
const GLOW_RY: f32 = 100.0;
const SEEK_TAIL: f32 = 96.0;
const SEEK_LEAD: f32 = 16.0;
const SEEK_RY: f32 = 30.0;
const FLUID_ROW_STEP: f32 = 6.0;
const FLUID_COL_STEP: f32 = 9.0;

/// 无封面时的中性雾灰基准色。
pub const FLUID_NEUTRAL_RGB: [f32; 3] = [0.62, 0.66, 0.74];

const CHASE_ROWS: [f32; 23] = [
    -16.0, -11.0, -8.2, -6.2, -4.6, -3.4, -2.4, -1.5, -1.0, -0.65, -0.32, 0.0, 0.32, 0.65, 1.0,
    1.5, 2.4, 3.4, 4.6, 6.2, 8.2, 11.0, 16.0,
];

/// 流彩云境状态机：
/// 中性微灰玻璃雾底 + 封面主色无跳变交叉淡入 + 光标散光 + 播放进度彗尾追光。
#[derive(Clone, Debug)]
pub struct FluidCloud {
    t: f64,
    tint_from: [f32; 3],
    tint_to: [f32; 3],
    tint_at: f64,
    cursor: Option<(f32, f32)>,
    glow: (f32, f32),
    glow_a: f32,
    glow_moving: bool,
    seek: Option<(f32, f32)>,
    seek_xy: (f32, f32),
    seek_a: f32,
    seek_hot: f32,
    opacity_override: Option<f32>,
}

impl Default for FluidCloud {
    fn default() -> Self {
        Self {
            t: 0.0,
            tint_from: FLUID_NEUTRAL_RGB,
            tint_to: FLUID_NEUTRAL_RGB,
            tint_at: f64::NEG_INFINITY,
            cursor: None,
            glow: (0.0, 0.0),
            glow_a: 0.0,
            glow_moving: false,
            seek: None,
            seek_xy: (0.0, 0.0),
            seek_a: 0.0,
            seek_hot: 0.0,
            opacity_override: None,
        }
    }
}

impl FluidCloud {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_opacity_override(&mut self, opacity: Option<f32>) {
        self.opacity_override = opacity.map(|v| v.clamp(0.45, 1.0));
    }

    pub fn neutral() -> [f32; 3] {
        FLUID_NEUTRAL_RGB
    }

    /// 推进一帧动画状态。
    pub fn advance(&mut self, time: f64, dt: f32) {
        self.t = time;
        let k = (dt * 15.0).clamp(0.0, 1.0);
        match self.cursor {
            Some((tx, ty)) => {
                let (dx, dy) = (tx - self.glow.0, ty - self.glow.1);
                self.glow.0 += dx * k;
                self.glow.1 += dy * k;
                self.glow_a += (1.0 - self.glow_a) * (dt * 5.5).clamp(0.0, 1.0);
                self.glow_moving = dx.abs() + dy.abs() > 0.35;
            }
            None => {
                self.glow_a += (0.0 - self.glow_a) * (dt * 6.5).clamp(0.0, 1.0);
                self.glow_moving = self.glow_a > 0.004;
            }
        }
        if self.glow_a < 0.003 {
            self.glow_a = 0.0;
        }

        match self.seek {
            Some((sx, sy)) => {
                let sk = (dt * 18.0).clamp(0.0, 1.0);
                self.seek_xy.0 += (sx - self.seek_xy.0) * sk;
                self.seek_xy.1 += (sy - self.seek_xy.1) * sk;
                self.seek_a += (self.seek_hot - self.seek_a) * (dt * 6.0).clamp(0.0, 1.0);
            }
            None => {
                self.seek_a += (0.0 - self.seek_a) * (dt * 6.0).clamp(0.0, 1.0);
            }
        }
        if self.seek_a < 0.003 {
            self.seek_a = 0.0;
        }
    }

    /// 更新岛体局部光标位置（移出岛体传 `None`）。
    pub fn set_cursor(&mut self, local_pos: Option<(f32, f32)>) {
        if let (Some(p), None) = (local_pos, self.cursor) {
            self.glow = p;
        }
        self.cursor = local_pos;
    }

    /// 更新岛体局部进度条头部位置与追光热度（暂停 `0.45`，播放 `0.62`，按住拖动 `1.0`）。
    pub fn set_seek(&mut self, head: Option<(f32, f32)>, hot: f32) {
        if let (Some(p), None) = (head, self.seek) {
            self.seek_xy = p;
            self.seek_a = 0.0;
        }
        self.seek = head;
        self.seek_hot = hot.clamp(0.0, 1.0);
    }

    /// 设置目标封面主色（0.45s 平滑交叉淡入，全程无亮度闪跳）。
    pub fn set_tint(&mut self, rgb: [f32; 3]) {
        if rgb == self.tint_to {
            return;
        }
        self.tint_from = self.tint_now();
        self.tint_to = rgb;
        self.tint_at = self.t;
    }

    /// 当前插值主色。
    pub fn tint_now(&self) -> [f32; 3] {
        let u = ((self.t - self.tint_at) / TINT_FADE_SECS).clamp(0.0, 1.0) as f32;
        let e = 1.0 - (1.0 - u).powi(3);
        [
            self.tint_from[0] + (self.tint_to[0] - self.tint_from[0]) * e,
            self.tint_from[1] + (self.tint_to[1] - self.tint_from[1]) * e,
            self.tint_from[2] + (self.tint_to[2] - self.tint_from[2]) * e,
        ]
    }

    /// 当前主色向白色提亮 `to_white` 后的 `Color32`（供进度条彗尾与追光同步变色）。
    pub fn tint_color(&self, to_white: f32) -> Color32 {
        let c = self.tint_now();
        let k = to_white.clamp(0.0, 1.0);
        let q = |v: f32| ((v + (1.0 - v) * k) * 255.0).round().clamp(0.0, 255.0) as u8;
        Color32::from_rgb(q(c[0]), q(c[1]), q(c[2]))
    }

    /// 从原始 RGBA 像素提取饱和度加权封面主色并归一化明度。
    pub fn tint_from_rgba(width: u32, height: u32, rgba: &[u8]) -> [f32; 3] {
        let (w, h) = (width as usize, height as usize);
        if w == 0 || h == 0 || rgba.len() < w.saturating_mul(h).saturating_mul(4) {
            return FLUID_NEUTRAL_RGB;
        }
        let step = (w.min(h) / 16).max(1);
        let (mut r, mut g, mut b, mut n) = (0.0_f32, 0.0_f32, 0.0_f32, 0.0_f32);
        let mut y = 0;
        while y < h {
            let mut x = 0;
            while x < w {
                let idx = (y * w + x) * 4;
                let (rr, gg, bb) = (
                    rgba[idx] as f32 / 255.0,
                    rgba[idx + 1] as f32 / 255.0,
                    rgba[idx + 2] as f32 / 255.0,
                );
                let mx = rr.max(gg).max(bb);
                let mn = rr.min(gg).min(bb);
                let sat = if mx > 0.001 { (mx - mn) / mx } else { 0.0 };
                let wgt = (0.25 + sat) * (0.30 + mx);
                r += rr * wgt;
                g += gg * wgt;
                b += bb * wgt;
                n += wgt;
                x += step;
            }
            y += step;
        }
        if n <= 0.0 {
            return FLUID_NEUTRAL_RGB;
        }
        normalize_tint([r / n, g / n, b / n])
    }

    /// 从 `egui::ColorImage` 提取封面主色。
    pub fn tint_from_image(image: &egui::ColorImage) -> [f32; 3] {
        let [w, h] = image.size;
        if w == 0 || h == 0 {
            return FLUID_NEUTRAL_RGB;
        }
        let step = (w.min(h) / 16).max(1);
        let (mut r, mut g, mut b, mut n) = (0.0_f32, 0.0_f32, 0.0_f32, 0.0_f32);
        let mut y = 0;
        while y < h {
            let mut x = 0;
            while x < w {
                let p = image.pixels[y * w + x];
                let (rr, gg, bb) = (p.r() as f32 / 255.0, p.g() as f32 / 255.0, p.b() as f32 / 255.0);
                let mx = rr.max(gg).max(bb);
                let mn = rr.min(gg).min(bb);
                let sat = if mx > 0.001 { (mx - mn) / mx } else { 0.0 };
                let wgt = (0.25 + sat) * (0.30 + mx);
                r += rr * wgt;
                g += gg * wgt;
                b += bb * wgt;
                n += wgt;
                x += step;
            }
            y += step;
        }
        if n <= 0.0 {
            return FLUID_NEUTRAL_RGB;
        }
        normalize_tint([r / n, g / n, b / n])
    }

    /// 无封面时的柔和标题哈希色。
    pub fn tint_from_title(title: &str) -> [f32; 3] {
        if title.trim().is_empty() {
            return FLUID_NEUTRAL_RGB;
        }
        let mut h: u32 = 2_166_136_261;
        for b in title.bytes() {
            h ^= b as u32;
            h = h.wrapping_mul(16_777_619);
        }
        normalize_tint(hsv_to_rgb((h % 360) as f32, 0.30, 0.92))
    }

    /// 是否仍处于过渡/追光动效中（用于静止零重绘省电门控）。
    pub fn animating(&self) -> bool {
        (self.t - self.tint_at) < TINT_FADE_SECS
            || self.glow_moving
            || (self.glow_a > 0.0 && self.glow_a < 0.996)
            || (self.seek_a - if self.seek.is_some() { self.seek_hot } else { 0.0 }).abs() > 0.004
    }

    /// 玻璃底色透明度 `(顶部, 底部)`：
    /// - 启用 Win11 实时毛玻璃时采用更通透的 `0.52`（收起）/ `0.72 -> 0.38`（展开），兼顾通透感与白底可读性；
    /// - 无实时模糊时回落经典悬浮云曲线 `0.52`（收起）/ `0.88 -> 0.34`（展开）。
    pub fn glass_alpha_ex(expand: f32, live_blur: bool) -> (f32, f32) {
        let pc = expand.clamp(0.0, 1.0);
        let collapsed = 0.52;
        let (exp_top, exp_bottom) = if live_blur {
            (0.72, 0.38)
        } else {
            (0.88, 0.34)
        };
        (
            collapsed + (exp_top - collapsed) * pc,
            collapsed + (exp_bottom - collapsed) * pc,
        )
    }

    /// 兼容默认调用：返回无实时模糊时的基础透明度曲线 `(顶部, 底部)`。
    pub fn glass_alpha(expand: f32) -> (f32, f32) {
        Self::glass_alpha_ex(expand, false)
    }

    /// 中性微灰明度（0..255）。
    pub fn gray_at(expand: f32, v: f32) -> f32 {
        let expand = expand.clamp(0.0, 1.0);
        let base = 54.0 + (36.0 - 54.0) * expand;
        let drop = (4.0 + 10.0 * expand) * v.clamp(0.0, 1.0);
        (base - drop).clamp(18.0, 80.0)
    }

    /// 合成局部坐标 `(x, y)` 处的未预乘 `Color32`（支持按是否启用实时毛玻璃自适应通透曲线）。
    pub fn compose_ex(
        &self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        expand: f32,
        live_blur: bool,
    ) -> Color32 {
        let w = w.max(1.0);
        let h = h.max(1.0);
        let (u, v) = ((x / w).clamp(0.0, 1.0), (y / h).clamp(0.0, 1.0));
        let expand = expand.clamp(0.0, 1.0);

        let a0 = if let Some(ov) = self.opacity_override {
            ov.clamp(0.45, 1.0)
        } else {
            let (at, ab) = Self::glass_alpha_ex(expand, live_blur);
            at + (ab - at) * v.powf(1.3)
        };
        let g = Self::gray_at(expand, v) / 255.0;
        let mut a = a0;
        let mut c = [g * a0; 3];

        let tint = self.tint_now();
        let edge = 0.22 + 0.78 * (-(u / 0.32).powi(2)).exp();
        source_over(&mut c, &mut a, tint, 0.22 * edge * (0.55 + 0.45 * expand));

        if self.glow_a > 0.003 {
            let dx = (x - self.glow.0) / GLOW_RX;
            let dy = (y - self.glow.1) / GLOW_RY;
            let e = (-(dx * dx + dy * dy) * 1.5).exp();
            source_over(&mut c, &mut a, [1.0, 1.0, 1.0], 0.12 * e * self.glow_a);
        }

        if self.seek_a > 0.003 {
            let dx = x - self.seek_xy.0;
            let along = if dx >= 0.0 {
                (-(dx / SEEK_LEAD).powi(2) * 1.6).exp()
            } else {
                (-(-dx / SEEK_TAIL).powf(1.3)).exp()
            };
            let dy = (y - self.seek_xy.1) / SEEK_RY;
            let e = along * (-(dy * dy) * 1.6).exp();
            source_over(&mut c, &mut a, tint, 0.065 * e * self.seek_a);
        }

        unmultiply_rgba(c, a)
    }

    /// 合成局部坐标 `(x, y)` 处的未预乘 `Color32`。
    pub fn compose(&self, x: f32, y: f32, w: f32, h: f32, expand: f32) -> Color32 {
        self.compose_ex(x, y, w, h, expand, false)
    }

    /// 构建圆角岛体二维采样着色网格 + 外沿 `1.0 / ppp` 物理像素抗锯齿羽化环（外环 `alpha = 0`）。
    pub fn build_shaded_shell_mesh(
        &self,
        rect: Rect,
        radius: f32,
        expand: f32,
        alpha: f32,
        ppp: f32,
    ) -> egui::Shape {
        self.build_shaded_shell_mesh_ex(rect, radius, expand, alpha, ppp, false)
    }

    /// 支持按 Win11 实时毛玻璃状态切换通透曲线的圆角岛体着色网格。
    pub fn build_shaded_shell_mesh_ex(
        &self,
        rect: Rect,
        radius: f32,
        expand: f32,
        alpha: f32,
        ppp: f32,
        live_blur: bool,
    ) -> egui::Shape {
        let a_scale = alpha.clamp(0.0, 1.0);
        if a_scale <= 0.005 || rect.width() < 2.0 || rect.height() < 2.0 {
            return egui::Shape::Noop;
        }
        let w = rect.width();
        let h = rect.height();
        let r = radius.min(w * 0.5).min(h * 0.5).max(0.0);
        let feather = 1.0 / ppp.max(0.5);

        let mut raw_rows: Vec<(f32, f32, f32)> = Vec::with_capacity(56);
        const N_CORNER: usize = 24;
        if r > 0.25 {
            for i in 0..=N_CORNER {
                let ang = (i as f32 / N_CORNER as f32) * FRAC_PI_2;
                let y = rect.top() + r - r * ang.cos();
                let inset = r - r * ang.sin();
                raw_rows.push((y, rect.left() + inset, rect.right() - inset));
            }
            if rect.bottom() - r > rect.top() + r + 0.25 {
                raw_rows.push((rect.bottom() - r, rect.left(), rect.right()));
            }
            for i in 1..=N_CORNER {
                let ang = (i as f32 / N_CORNER as f32) * FRAC_PI_2;
                let y = rect.bottom() - r + r * ang.sin();
                let inset = r - r * ang.cos();
                raw_rows.push((y, rect.left() + inset, rect.right() - inset));
            }
        } else {
            raw_rows.push((rect.top(), rect.left(), rect.right()));
            raw_rows.push((rect.bottom(), rect.left(), rect.right()));
        }

        let rows = densify_rows(raw_rows);
        let cols = ((w / FLUID_COL_STEP).ceil() as usize).clamp(10, 64);

        let shade = |px: f32, py: f32| -> Color32 {
            let base = self.compose_ex(px - rect.left(), py - rect.top(), w, h, expand, live_blur);
            let [cr, cg, cb, ca] = base.to_srgba_unmultiplied();
            Color32::from_rgba_unmultiplied(cr, cg, cb, ((ca as f32) * a_scale).round() as u8)
        };

        let mut mesh = egui::Mesh::default();
        mesh.vertices.reserve(rows.len() * cols * 4 + rows.len() * 8);
        mesh.indices.reserve(rows.len() * cols * 6 + rows.len() * 12);

        for pair in rows.windows(2) {
            let (ya, la, ra) = pair[0];
            let (yb, lb, rb) = pair[1];
            for i in 0..cols {
                let t0 = i as f32 / cols as f32;
                let t1 = (i + 1) as f32 / cols as f32;
                let ax0 = la + (ra - la) * t0;
                let ax1 = la + (ra - la) * t1;
                let bx0 = lb + (rb - lb) * t0;
                let bx1 = lb + (rb - lb) * t1;
                let id = mesh.vertices.len() as u32;
                mesh.colored_vertex(Pos2::new(ax0, ya), shade(ax0, ya));
                mesh.colored_vertex(Pos2::new(ax1, ya), shade(ax1, ya));
                mesh.colored_vertex(Pos2::new(bx1, yb), shade(bx1, yb));
                mesh.colored_vertex(Pos2::new(bx0, yb), shade(bx0, yb));
                mesh.add_triangle(id, id + 1, id + 2);
                mesh.add_triangle(id, id + 2, id + 3);
            }
        }

        // 顺时针闭合轮廓：右侧自上而下 + 底边横向分段 + 左侧自下而上 + 顶边横向分段
        let mut perim: Vec<Pos2> = Vec::with_capacity(rows.len() * 2 + cols * 2);
        if let Some(&(yt, lt, rt)) = rows.first() {
            if rt - lt > 0.5 {
                for i in 0..cols {
                    let t = i as f32 / cols as f32;
                    perim.push(Pos2::new(lt + (rt - lt) * t, yt));
                }
            }
        }
        for &(y, _, rx) in &rows {
            push_unique_pt(&mut perim, Pos2::new(rx, y));
        }
        if let Some(&(yb, lb, rb)) = rows.last() {
            if rb - lb > 0.5 {
                for i in 1..cols {
                    let t = i as f32 / cols as f32;
                    push_unique_pt(&mut perim, Pos2::new(rb - (rb - lb) * t, yb));
                }
            }
        }
        for &(y, lx, _) in rows.iter().rev() {
            push_unique_pt(&mut perim, Pos2::new(lx, y));
        }
        if perim.len() >= 3 && (perim[0] - *perim.last().unwrap()).length() < 0.05 {
            perim.pop();
        }

        let m = perim.len();
        if m >= 3 {
            let seg_normal = |a: Pos2, b: Pos2| -> Vec2 {
                let d = (b - a).normalized();
                Vec2::new(d.y, -d.x)
            };
            let vert_normal = |idx: usize| -> Vec2 {
                let prev = seg_normal(perim[(idx + m - 1) % m], perim[idx]);
                let next = seg_normal(perim[idx], perim[(idx + 1) % m]);
                (prev + next) / (1.0 + prev.dot(next)).max(0.25)
            };
            let clear_col = |p: Pos2| -> Color32 {
                let c = shade(p.x, p.y);
                let [cr, cg, cb, _] = c.to_srgba_unmultiplied();
                Color32::from_rgba_unmultiplied(cr, cg, cb, 0)
            };
            for i in 0..m {
                let j = (i + 1) % m;
                let (a, b) = (perim[i], perim[j]);
                let (na, nb) = (vert_normal(i), vert_normal(j));
                let oa = a + na * feather;
                let ob = b + nb * feather;
                let base = mesh.vertices.len() as u32;
                mesh.colored_vertex(a, shade(a.x, a.y));
                mesh.colored_vertex(b, shade(b.x, b.y));
                mesh.colored_vertex(ob, clear_col(ob));
                mesh.colored_vertex(oa, clear_col(oa));
                mesh.add_triangle(base, base + 1, base + 2);
                mesh.add_triangle(base, base + 2, base + 3);
            }
        }

        egui::Shape::mesh(mesh)
    }

    /// 构建贴顶凹肩刘海态的二维着色网格（`notch_sections` 梯形分格 + 开放 U 形 `1.0 / ppp` 羽化带，顶边齐平不羽化）。
    #[allow(clippy::too_many_arguments)]
    pub fn build_shaded_notch_mesh_ex(
        &self,
        rect: Rect,
        flare: f32,
        flare_h: f32,
        radius: f32,
        phase: f32,
        alpha: f32,
        ppp: f32,
        live_blur: bool,
    ) -> egui::Shape {
        let a_scale = alpha.clamp(0.0, 1.0);
        if a_scale <= 0.005 || rect.width() < 2.0 || rect.height() < 2.0 {
            return egui::Shape::Noop;
        }
        let raw_rows = crate::ui::notch_shape::notch_sections(rect, flare, flare_h, radius);
        if raw_rows.len() < 2 {
            return egui::Shape::Noop;
        }
        let rows = densify_rows(raw_rows);
        let w = rect.width();
        let h = rect.height();
        let feather = 1.0 / ppp.max(0.5);
        let cols = (((w + flare.max(0.0) * 2.0) / FLUID_COL_STEP).ceil() as usize).clamp(10, 64);

        let shade = |px: f32, py: f32| -> Color32 {
            let base = self.compose_ex(px - rect.left(), py - rect.top(), w, h, phase, live_blur);
            let [cr, cg, cb, ca] = base.to_srgba_unmultiplied();
            Color32::from_rgba_unmultiplied(cr, cg, cb, ((ca as f32) * a_scale).round() as u8)
        };

        let mut mesh = egui::Mesh::default();
        mesh.vertices.reserve(rows.len() * cols * 4 + rows.len() * 8);
        mesh.indices.reserve(rows.len() * cols * 6 + rows.len() * 12);

        for pair in rows.windows(2) {
            let (ya, la, ra) = pair[0];
            let (yb, lb, rb) = pair[1];
            for i in 0..cols {
                let t0 = i as f32 / cols as f32;
                let t1 = (i + 1) as f32 / cols as f32;
                let ax0 = la + (ra - la) * t0;
                let ax1 = la + (ra - la) * t1;
                let bx0 = lb + (rb - lb) * t0;
                let bx1 = lb + (rb - lb) * t1;
                let id = mesh.vertices.len() as u32;
                mesh.colored_vertex(Pos2::new(ax0, ya), shade(ax0, ya));
                mesh.colored_vertex(Pos2::new(ax1, ya), shade(ax1, ya));
                mesh.colored_vertex(Pos2::new(bx1, yb), shade(bx1, yb));
                mesh.colored_vertex(Pos2::new(bx0, yb), shade(bx0, yb));
                mesh.add_triangle(id, id + 1, id + 2);
                mesh.add_triangle(id, id + 2, id + 3);
            }
        }

        // 开放 U 形外轮廓（右上肩顶 -> 右侧 -> 底边分段 -> 左侧 -> 左上肩顶，跳过贴顶水平边）
        let mut perim: Vec<Pos2> = Vec::with_capacity(rows.len() * 2 + cols);
        for &(y, _, rx) in &rows {
            push_unique_pt(&mut perim, Pos2::new(rx, y));
        }
        if let Some(&(yb, lb, rb)) = rows.last() {
            if rb - lb > 0.5 {
                for i in 1..cols {
                    let t = i as f32 / cols as f32;
                    push_unique_pt(&mut perim, Pos2::new(rb - (rb - lb) * t, yb));
                }
            }
        }
        for &(y, lx, _) in rows.iter().rev() {
            push_unique_pt(&mut perim, Pos2::new(lx, y));
        }

        let m = perim.len();
        if m >= 2 {
            let clear_col = |p: Pos2| -> Color32 {
                let c = shade(p.x, p.y);
                let [cr, cg, cb, _] = c.to_srgba_unmultiplied();
                Color32::from_rgba_unmultiplied(cr, cg, cb, 0)
            };
            for i in 0..m - 1 {
                let (a, b) = (perim[i], perim[i + 1]);
                if a.y <= rect.top() + 0.01 && b.y <= rect.top() + 0.01 {
                    continue;
                }
                let na = crate::ui::notch_shape::notch_edge_normal(&perim, i);
                let nb = crate::ui::notch_shape::notch_edge_normal(&perim, i + 1);
                let oa = a + na * feather;
                let ob = b + nb * feather;
                let base = mesh.vertices.len() as u32;
                mesh.colored_vertex(a, shade(a.x, a.y));
                mesh.colored_vertex(b, shade(b.x, b.y));
                mesh.colored_vertex(ob, clear_col(ob));
                mesh.colored_vertex(oa, clear_col(oa));
                mesh.add_triangle(base, base + 1, base + 2);
                mesh.add_triangle(base, base + 2, base + 3);
            }
        }

        egui::Shape::mesh(mesh)
    }

    /// 绘制解析式进度条追光彗尾（五层连续函数单网格合成：外晕 + 已播底光 + 中轴光带 + 亮核 + 楔形尖光针）。
    pub fn paint_chase_comet(
        &self,
        painter: &egui::Painter,
        bar_rect: Rect,
        frac: f32,
        hot: f32,
        s: f32,
    ) {
        let s = s.max(0.5);
        let frac = frac.clamp(0.0, 1.0);
        let bw_dip = bar_rect.width() / s;
        let span = bw_dip * frac;
        if span < 0.5 || bar_rect.height() < 0.5 {
            return;
        }
        let th = (bar_rect.height() / s).max(1.0);
        let hot = hot.clamp(0.0, 1.0);

        // 已播放段柔和亮底
        painter.rect_filled(
            Rect::from_min_size(
                bar_rect.min,
                Vec2::new((bar_rect.width() * frac).max(bar_rect.height()), bar_rect.height()),
            ),
            bar_rect.height() * 0.5,
            self.tint_color(0.78),
        );

        let tint = self.tint_color(0.30);
        let tail = 30.0 + 26.0 * hot;
        let sy = th * 0.46;
        let by = th * 1.15 + 1.4 * hot;
        let cx = th * 1.1;
        let cy = th * 0.9;
        let nx = th * 0.85;
        let ny = th * 0.32;
        let ramp = 6.0_f32;
        let lead = 6.0_f32;

        let ppp = painter.ctx().pixels_per_point().max(0.5);
        let pixel = 1.0 / (s * ppp).max(0.1);
        let filter_variance = pixel * pixel / 6.0;
        let filtered = |offset: f32, width: f32| -> f32 {
            let variance = width * width + filter_variance;
            width / variance.sqrt() * (-offset * offset / variance).exp()
        };

        let a_halo = 0.045 + 0.045 * hot;
        let a_under = 0.26 + 0.10 * hot;
        let a_band = 0.16 + 0.16 * hot;
        let a_core = 0.24 + 0.22 * hot;
        let a_needle = 0.50 + 0.30 * hot;

        let c_halo = lerp_rgba(tint, Color32::WHITE, 0.34);
        let c_under = lerp_rgba(tint, Color32::WHITE, 0.46);
        let c_band = lerp_rgba(tint, Color32::WHITE, 0.66);
        let c_core = lerp_rgba(tint, Color32::WHITE, 0.90);
        let c_needle = lerp_rgba(tint, Color32::WHITE, 0.97);

        let head = span;
        let n_back = (span / 1.0).ceil().max(2.0) as usize;
        let n_fwd = (lead / 0.6).ceil().max(2.0) as usize;
        let mut xs = Vec::with_capacity(n_back + n_fwd + 1);
        for i in 0..=n_back {
            xs.push(span * (i as f32 / n_back as f32));
        }
        for i in 1..=n_fwd {
            xs.push(head + lead * (i as f32 / n_fwd as f32));
        }
        let cols = xs.len();

        let origin_x = bar_rect.left();
        let center_y = bar_rect.center().y;
        let mut mesh = egui::Mesh::default();
        mesh.vertices.reserve(cols * CHASE_ROWS.len());

        for off in CHASE_ROWS {
            for &x in &xs {
                let d = head - x;
                let back = (-(d.max(0.0) / tail).powf(1.35)).exp();
                let d_front = d - off.abs();
                let fwd = if d_front >= 0.0 {
                    1.0
                } else {
                    let q = (-d_front / lead).min(1.0);
                    (1.0 - q).powi(2) * (1.0 + 2.0 * q)
                };
                let st = (x / ramp).clamp(0.0, 1.0);
                let start = st * st * (3.0 - 2.0 * st);
                let prof = back * fwd * start;

                let t_along = (d.max(0.0) / tail).min(1.0);
                let taper = 0.48 + 0.52 * t_along;
                let taper_halo = 0.40 + 0.60 * t_along;
                let halo = (-(off / (by * taper_halo)).powi(2)).exp();
                let band = filtered(off, sy * taper / 1.2_f32.sqrt());
                let core = (-((d / (cx * (0.6 + 0.4 * t_along))).powi(2)
                    + (off / (cy * (0.5 + 0.5 * t_along))).powi(2))
                    * 1.4)
                    .exp();
                let needle =
                    (-(d / nx).powi(2) * 1.2).exp() * filtered(off, ny / 1.2_f32.sqrt());

                let mut acc = [0.0_f32; 3];
                let mut inv = 1.0_f32;
                let mut put = |col: Color32, sa: f32| {
                    let sa = sa.clamp(0.0, 1.0);
                    if sa <= 0.002 {
                        return;
                    }
                    let [cr, cg, cb, _] = col.to_srgba_unmultiplied();
                    acc[0] += cr as f32 / 255.0 * sa * inv;
                    acc[1] += cg as f32 / 255.0 * sa * inv;
                    acc[2] += cb as f32 / 255.0 * sa * inv;
                    inv *= 1.0 - sa;
                };
                put(c_halo, a_halo * prof * halo);
                put(c_under, a_under * fwd * start * band);
                put(c_band, a_band * prof * band);
                put(c_core, a_core * core * fwd);
                put(c_needle, a_needle * needle);

                let a = 1.0 - inv;
                let inv_a = if a > 1e-4 { 1.0 / a } else { 0.0 };
                let q = |v: f32| (v * inv_a * 255.0).round().clamp(0.0, 255.0) as u8;
                let col = Color32::from_rgba_unmultiplied(
                    q(acc[0]),
                    q(acc[1]),
                    q(acc[2]),
                    (a * 255.0).round().clamp(0.0, 255.0) as u8,
                );
                mesh.colored_vertex(Pos2::new(origin_x + x * s, center_y + off * s), col);
            }
        }

        let stride = cols as u32;
        for j in 0..CHASE_ROWS.len() as u32 - 1 {
            for i in 0..stride - 1 {
                let a = j * stride + i;
                let b = a + 1;
                let d = a + stride;
                let e = d + 1;
                mesh.add_triangle(a, b, e);
                mesh.add_triangle(a, e, d);
            }
        }
        painter.add(egui::Shape::mesh(mesh));
    }
}

/// 在 `egui::Context` 临时状态中共享访问全局 `FluidCloud` 实例。
pub fn with_active_fluid_cloud<R>(
    ctx: &egui::Context,
    f: impl FnOnce(&mut FluidCloud) -> R,
) -> R {
    let id = egui::Id::new("peeko_active_fluid_cloud_state");
    let mut state = ctx.data_mut(|d| d.get_temp::<FluidCloud>(id)).unwrap_or_default();
    let out = f(&mut state);
    ctx.data_mut(|d| d.insert_temp(id, state));
    out
}

fn push_unique_pt(pts: &mut Vec<Pos2>, p: Pos2) {
    if pts.last().is_none_or(|&prev| (prev - p).length() >= 0.05) {
        pts.push(p);
    }
}

fn densify_rows(rows: Vec<(f32, f32, f32)>) -> Vec<(f32, f32, f32)> {
    let mut out = Vec::with_capacity(rows.len() * 3);
    for w in rows.windows(2) {
        let (ya, la, ra) = w[0];
        let (yb, lb, rb) = w[1];
        out.push(w[0]);
        let n = ((yb - ya) / FLUID_ROW_STEP).ceil() as usize;
        for i in 1..n {
            let t = i as f32 / n as f32;
            out.push((ya + (yb - ya) * t, la + (lb - la) * t, ra + (rb - ra) * t));
        }
    }
    if let Some(&last) = rows.last() {
        out.push(last);
    }
    out
}

fn normalize_tint(c: [f32; 3]) -> [f32; 3] {
    let mx = c[0].max(c[1]).max(c[2]).max(1e-3);
    let k = 0.90 / mx;
    [(c[0] * k).min(1.0), (c[1] * k).min(1.0), (c[2] * k).min(1.0)]
}

fn source_over(c: &mut [f32; 3], a: &mut f32, src: [f32; 3], sa: f32) {
    let sa = sa.clamp(0.0, 1.0);
    if sa <= 0.0005 {
        return;
    }
    for i in 0..3 {
        c[i] = c[i] * (1.0 - sa) + src[i] * sa;
    }
    *a += sa * (1.0 - *a);
}

fn unmultiply_rgba(c: [f32; 3], a: f32) -> Color32 {
    let inv = if a > 1e-4 { 1.0 / a } else { 0.0 };
    let q = |v: f32| (v * inv * 255.0).round().clamp(0.0, 255.0) as u8;
    Color32::from_rgba_unmultiplied(
        q(c[0]),
        q(c[1]),
        q(c[2]),
        (a.clamp(0.0, 1.0) * 255.0).round() as u8,
    )
}

fn hsv_to_rgb(h: f32, s: f32, v: f32) -> [f32; 3] {
    let h = h.rem_euclid(360.0) / 60.0;
    let c = v * s;
    let x = c * (1.0 - (h % 2.0 - 1.0).abs());
    let (r, g, b) = match h as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = v - c;
    [r + m, g + m, b + m]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::DesktopSkinPreset;
    use crate::ui::theme::wcag_contrast;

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
}
