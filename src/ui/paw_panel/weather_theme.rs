use crate::config::{DesktopSkinPreset, PawTab};
use crate::ui::island_paint::{effective_page_preset, page_domain_colors};
use crate::ui::theme::{ensure_contrast_over, mix_rgb, DesktopSkinPalette};
use eframe::egui::Color32;

#[derive(Clone, Copy)]
pub(super) struct WeatherPageTheme {
    pub(super) primary: Color32,
    pub(super) secondary: Color32,
    pub(super) accent: Color32,
    pub(super) high: Color32,
    pub(super) low: Color32,
    pub(super) precip: Color32,
    pub(super) surface: Color32,
    pub(super) today_bg: Color32,
    pub(super) today_border: Color32,
    pub(super) divider: Color32,
    #[allow(dead_code)]
    pub(super) temperature_guide: Color32,
    pub(super) card_bg: Color32,
    pub(super) card_border: Color32,
    pub(super) is_dark: bool,
}

const fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

pub(super) fn weather_page_theme(
    preset: DesktopSkinPreset,
    base: DesktopSkinPalette,
) -> WeatherPageTheme {
    use DesktopSkinPreset::*;
    let domain = page_domain_colors(PawTab::Weather, &base);
    let (accent, high, low, precip) = match effective_page_preset(preset, &base) {
        FluidCloud => (rgb(0xB5DEEF), rgb(0xFFD08A), rgb(0x98CFF1), rgb(0xA5DEF6)),
        ClassicBlack => (rgb(0xFFC477), rgb(0xFFC477), rgb(0x8DC8FF), rgb(0x8DD8EF)),
        WarmPorcelain => (rgb(0x865826), rgb(0xA95325), rgb(0x3B6889), rgb(0x216B85)),
        MistMica => (rgb(0x345D9C), rgb(0xAB5424), rgb(0x3665A4), rgb(0x286BA7)),
        _ => (domain.accent, rgb(0xEA8A1A), rgb(0x2576E8), base.sapphire),
    };
    let today_bg = mix_rgb(
        base.stage_card,
        accent,
        if base.is_dark { 0.09 } else { 0.06 },
    );
    let readable =
        |ink| ensure_contrast_over(ensure_contrast_over(ink, base.surface, 4.5), today_bg, 4.5);
    let guide = mix_rgb(base.stage_card, base.text_secondary, 0.55);
    let guide = ensure_contrast_over(
        ensure_contrast_over(guide, base.surface, 3.0),
        today_bg,
        3.0,
    );
    WeatherPageTheme {
        primary: base.text_primary,
        secondary: base.text_secondary,
        accent: readable(accent),
        high: readable(high),
        low: readable(low),
        precip: readable(precip),
        surface: base.surface,
        today_bg,
        today_border: mix_rgb(today_bg, accent, 0.26),
        divider: base.hairline,
        temperature_guide: guide,
        card_bg: base.stage_card,
        card_border: base.stage_border,
        is_dark: base.is_dark,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::theme::wcag_contrast;

    #[test]
    fn temperature_guides_contrast_with_panel_and_today_column() {
        for preset in DesktopSkinPreset::ALL {
            for minute in [720, 1340] {
                let base = DesktopSkinPalette::resolve(preset, minute, false);
                let theme = weather_page_theme(preset, base);
                for background in [base.surface, theme.today_bg] {
                    assert!(
                        wcag_contrast(theme.temperature_guide, background) >= 3.0,
                        "temperature guide contrast missed target for {preset:?} at {minute}",
                    );
                }
            }
        }
    }
}
