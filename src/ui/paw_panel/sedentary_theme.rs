use crate::config::DesktopSkinPreset;
use crate::ui::theme::{ensure_contrast_over, mix_rgb, DesktopSkinPalette};
use eframe::egui::Color32;

#[derive(Clone, Copy)]
pub(super) struct SedentaryPageTheme {
    pub(super) primary: Color32,
    pub(super) secondary: Color32,
    pub(super) muted: Color32,
    pub(super) accent: Color32,
    pub(super) chair_normal: Color32,
    pub(super) chair_overdue: Color32,
    pub(super) chair_disabled: Color32,
    pub(super) normal_btn_hover: Color32,
    pub(super) normal_btn_border: Color32,
    pub(super) normal_btn_ink: Color32,
    pub(super) due_bg: Color32,
    pub(super) due_hover: Color32,
    pub(super) due_ink: Color32,
    pub(super) divider: Color32,
    pub(super) switch_on: Color32,
    pub(super) switch_off: Color32,
    pub(super) switch_knob_on: Color32,
    pub(super) switch_knob_off: Color32,
}

pub(super) fn sedentary_page_theme(
    _preset: DesktopSkinPreset,
    base: DesktopSkinPalette,
) -> SedentaryPageTheme {
    let (accent, chair_normal, chair_overdue) = if base.is_dark {
        (
            Color32::from_rgb(0x99, 0xD5, 0xA2),
            Color32::from_rgb(0x99, 0xD5, 0xA2),
            Color32::from_rgb(0xA8, 0xE6, 0xB2),
        )
    } else {
        (
            Color32::from_rgb(0x3C, 0x7E, 0x58),
            Color32::from_rgb(0x3C, 0x7E, 0x58),
            Color32::from_rgb(0x2D, 0x82, 0x57),
        )
    };

    let chair_disabled = mix_rgb(
        base.surface,
        base.text_secondary,
        if base.is_dark { 0.45 } else { 0.42 },
    );

    let normal_btn_border = mix_rgb(base.surface, accent, 0.45);
    let normal_btn_hover = mix_rgb(
        base.surface,
        accent,
        if base.is_dark { 0.14 } else { 0.12 },
    );
    let normal_btn_ink = ensure_contrast_over(
        ensure_contrast_over(base.text_primary, base.surface, 4.5),
        normal_btn_hover,
        4.5,
    );

    let (due_bg, due_hover, raw_due_ink) = if base.is_dark {
        (
            Color32::from_rgb(0xA4, 0xE0, 0xAE),
            Color32::from_rgb(0xB5, 0xE9, 0xBE),
            Color32::from_rgb(0x12, 0x2B, 0x1A),
        )
    } else {
        (
            Color32::from_rgb(0x2D, 0x82, 0x57),
            Color32::from_rgb(0x24, 0x6E, 0x49),
            Color32::WHITE,
        )
    };
    let due_ink = ensure_contrast_over(ensure_contrast_over(raw_due_ink, due_bg, 4.5), due_hover, 4.5);

    let divider = mix_rgb(
        base.surface,
        base.text_primary,
        if base.is_dark { 0.14 } else { 0.12 },
    );

    let (switch_on, switch_off, switch_knob_on, switch_knob_off) = if base.is_dark {
        (
            Color32::from_rgb(0x98, 0xD8, 0xA2),
            mix_rgb(base.surface, Color32::WHITE, 0.22),
            Color32::from_rgb(0x14, 0x26, 0x1B),
            Color32::from_rgb(0xC8, 0xCC, 0xD4),
        )
    } else {
        (
            Color32::from_rgb(0x2D, 0x82, 0x57),
            mix_rgb(base.surface, base.text_primary, 0.22),
            Color32::WHITE,
            Color32::WHITE,
        )
    };

    SedentaryPageTheme {
        primary: base.text_primary,
        secondary: base.text_secondary,
        muted: base.text_muted,
        accent,
        chair_normal,
        chair_overdue,
        chair_disabled,
        normal_btn_hover,
        normal_btn_border,
        normal_btn_ink,
        due_bg,
        due_hover,
        due_ink,
        divider,
        switch_on,
        switch_off,
        switch_knob_on,
        switch_knob_off,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::theme::wcag_contrast;

    #[test]
    fn sedentary_controls_maintain_wcag_contrast_and_opaque_strokes_in_every_skin() {
        for preset in DesktopSkinPreset::ALL {
            for minutes in [8 * 60, 12 * 60, 18 * 60 + 15, 22 * 60] {
                let skin = DesktopSkinPalette::resolve(preset, minutes, false);
                let theme = sedentary_page_theme(preset, skin);
                assert_eq!(theme.due_bg.a(), 255, "{preset:?} overdue fill must be opaque");
                assert_eq!(
                    theme.normal_btn_border.a(),
                    255,
                    "{preset:?} normal button border must be opaque"
                );
                assert!(
                    wcag_contrast(theme.due_ink, theme.due_bg) >= 4.5,
                    "{preset:?} overdue button at {minutes}"
                );
                assert!(
                    wcag_contrast(theme.due_ink, theme.due_hover) >= 4.5,
                    "{preset:?} hovered overdue button at {minutes}"
                );
                assert!(
                    wcag_contrast(theme.normal_btn_ink, theme.normal_btn_hover) >= 4.5,
                    "{preset:?} hovered normal button at {minutes}"
                );
            }
        }
    }
}
