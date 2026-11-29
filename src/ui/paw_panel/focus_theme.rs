use crate::config::DesktopSkinPreset;
use crate::ui::theme::{ensure_contrast_over, mix_rgb, DesktopSkinPalette};
use eframe::egui::Color32;

#[derive(Clone, Copy)]
pub(super) struct FocusPageTheme {
    pub(super) primary: Color32,
    pub(super) secondary: Color32,
    pub(super) muted: Color32,
    pub(super) accent: Color32,
    pub(super) coral: Color32,
    pub(super) status_dot: Color32,
    pub(super) paused_dot: Color32,
    pub(super) track: Color32,
    pub(super) track_tick: Color32,
    pub(super) main_bg: Color32,
    pub(super) main_hover: Color32,
    pub(super) main_ink: Color32,
    pub(super) pause_bg: Color32,
    pub(super) pause_hover: Color32,
    pub(super) pause_border: Color32,
    pub(super) pause_ink: Color32,
}

pub(super) fn focus_page_theme(
    _preset: DesktopSkinPreset,
    base: DesktopSkinPalette,
    is_break: bool,
) -> FocusPageTheme {
    let coral = if base.is_dark {
        Color32::from_rgb(0xEA, 0x84, 0x6B)
    } else {
        Color32::from_rgb(0xBE, 0x4B, 0x31)
    };
    let coral_hover = if base.is_dark {
        Color32::from_rgb(0xF2, 0x95, 0x7E)
    } else {
        Color32::from_rgb(0xAA, 0x40, 0x28)
    };
    let sage = if base.is_dark {
        Color32::from_rgb(0x7C, 0xC9, 0x9A)
    } else {
        Color32::from_rgb(0x2E, 0x7C, 0x55)
    };
    let sage_hover = if base.is_dark {
        Color32::from_rgb(0x90, 0xD6, 0xAC)
    } else {
        Color32::from_rgb(0x24, 0x67, 0x45)
    };

    let (main_bg, main_hover, raw_ink) = if is_break {
        (
            sage,
            sage_hover,
            if base.is_dark {
                Color32::from_rgb(0x11, 0x24, 0x19)
            } else {
                Color32::WHITE
            },
        )
    } else {
        (
            coral,
            coral_hover,
            if base.is_dark {
                Color32::from_rgb(0x1E, 0x14, 0x11)
            } else {
                Color32::WHITE
            },
        )
    };
    let main_ink = ensure_contrast_over(ensure_contrast_over(raw_ink, main_bg, 4.5), main_hover, 4.5);

    let accent = main_bg;
    let status_dot = if is_break {
        sage
    } else if base.is_dark {
        Color32::from_rgb(0xE9, 0x83, 0x6B)
    } else {
        coral
    };
    let paused_dot = if base.is_dark {
        Color32::from_rgb(0xE9, 0xB5, 0x62)
    } else {
        Color32::from_rgb(0xB8, 0x7A, 0x1E)
    };

    let (pause_bg, pause_hover, pause_border) = if base.is_dark {
        (
            mix_rgb(base.surface, Color32::WHITE, 0.11),
            mix_rgb(base.surface, Color32::WHITE, 0.17),
            mix_rgb(base.surface, Color32::WHITE, 0.24),
        )
    } else {
        (
            base.neutral_chip,
            base.neutral_chip_hover,
            mix_rgb(base.surface, base.text_primary, 0.24),
        )
    };
    let pause_ink = ensure_contrast_over(
        ensure_contrast_over(base.text_primary, pause_bg, 4.5),
        pause_hover,
        4.5,
    );

    let track = mix_rgb(
        base.surface,
        base.text_primary,
        if base.is_dark { 0.14 } else { 0.12 },
    );
    let track_tick = mix_rgb(
        base.surface,
        base.text_primary,
        if base.is_dark { 0.30 } else { 0.28 },
    );

    FocusPageTheme {
        primary: base.text_primary,
        secondary: base.text_secondary,
        muted: base.text_muted,
        accent,
        coral,
        status_dot,
        paused_dot,
        track,
        track_tick,
        main_bg,
        main_hover,
        main_ink,
        pause_bg,
        pause_hover,
        pause_border,
        pause_ink,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::theme::wcag_contrast;

    #[test]
    fn rest_uses_a_distinct_accent_and_readable_controls_in_every_skin() {
        for preset in DesktopSkinPreset::ALL {
            for minutes in [8 * 60, 12 * 60, 18 * 60 + 15, 22 * 60] {
                let skin = DesktopSkinPalette::resolve(preset, minutes, false);
                let focus = focus_page_theme(preset, skin, false);
                let rest = focus_page_theme(preset, skin, true);
                assert_ne!(focus.accent, rest.accent, "{preset:?} at {minutes}");
                for theme in [focus, rest] {
                    assert_eq!(theme.main_bg.a(), 255, "{preset:?} opaque CTA fill");
                    assert_eq!(theme.pause_border.a(), 255, "{preset:?} opaque pause border");
                    assert!(
                        wcag_contrast(theme.main_ink, theme.main_bg) >= 4.5,
                        "{preset:?} main button at {minutes}"
                    );
                    assert!(
                        wcag_contrast(theme.main_ink, theme.main_hover) >= 4.5,
                        "{preset:?} hovered button at {minutes}"
                    );
                    assert!(
                        wcag_contrast(theme.pause_ink, theme.pause_bg) >= 4.5,
                        "{preset:?} pause button at {minutes}"
                    );
                    assert!(
                        wcag_contrast(theme.pause_ink, theme.pause_hover) >= 4.5,
                        "{preset:?} hovered pause button at {minutes}"
                    );
                }
            }
        }
    }
}
