use super::primitives::paint_radial_glow;
use super::weather_art_parts::{
    paint_faceted_lightning, paint_glossy_raindrop, paint_mist_ribbon, paint_moon_part,
    paint_rain_curtain, paint_snowflake_crystal, paint_sun_part, paint_volumetric_cloud,
};
use super::{fade_alpha, lerp_rgba, rgb};
use eframe::egui::{self, Color32, Pos2, Vec2};
use std::f32::consts::TAU;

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
pub(super) enum WeatherTier {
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
pub(super) struct WeatherPalette {
    pub(super) is_light: bool,
    pub(super) sun_core: Color32,
    pub(super) sun_mid: Color32,
    pub(super) sun_rim: Color32,
    pub(super) sun_ray: Color32,
    pub(super) sun_glow: Color32,
    pub(super) moon_top: Color32,
    pub(super) moon_mid: Color32,
    pub(super) moon_bot: Color32,
    pub(super) moon_rim: Color32,
    pub(super) moon_glow: Color32,
    pub(super) star: Color32,
    pub(super) cloud_top: Color32,
    pub(super) cloud_mid: Color32,
    pub(super) cloud_bot: Color32,
    pub(super) cloud_rim: Color32,
    pub(super) cloud_shadow: Color32,
    pub(super) cloud_back_top: Color32,
    pub(super) cloud_back_bot: Color32,
    pub(super) rain_cloud_top: Color32,
    pub(super) rain_cloud_mid: Color32,
    pub(super) rain_cloud_bot: Color32,
    pub(super) heavy_cloud_top: Color32,
    pub(super) heavy_cloud_mid: Color32,
    pub(super) heavy_cloud_bot: Color32,
    pub(super) storm_top: Color32,
    pub(super) storm_mid: Color32,
    pub(super) storm_bot: Color32,
    pub(super) fog_cloud_top: Color32,
    pub(super) fog_cloud_bot: Color32,
    pub(super) fog_ribbon: Color32,
    pub(super) frost_cloud_top: Color32,
    pub(super) frost_cloud_bot: Color32,
    pub(super) rain_body: Color32,
    pub(super) rain_deep: Color32,
    pub(super) rain_spec: Color32,
    pub(super) drizzle_body: Color32,
    pub(super) drizzle_deep: Color32,
    pub(super) snow_crystal: Color32,
    pub(super) snow_core: Color32,
    pub(super) snow_glow: Color32,
    pub(super) bolt_outer: Color32,
    pub(super) bolt_mid: Color32,
    pub(super) bolt_core: Color32,
    pub(super) bolt_glow: Color32,
}

impl WeatherPalette {
    pub(super) fn resolve(is_light_skin: bool) -> Self {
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
pub(super) struct CloudStyle {
    pub(super) top: Color32,
    pub(super) mid: Color32,
    pub(super) bot: Color32,
    pub(super) rim: Color32,
    pub(super) shadow: Color32,
    pub(super) bounce: Option<(Vec2, Color32)>,
    pub(super) full_rim: bool,
    pub(super) upper_highlight: f32,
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
