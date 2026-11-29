use crate::config::DesktopSkinPreset;
use crate::ui::theme::{ensure_contrast_over, mix_rgb, DesktopSkinPalette};
use eframe::egui::Color32;

#[derive(Clone, Copy)]
pub(super) struct TodoPageTheme {
    pub(super) primary: Color32,
    pub(super) secondary: Color32,
    pub(super) muted: Color32,
    pub(super) accent: Color32,
    pub(super) divider: Color32,
    pub(super) check_fill: Color32,
    pub(super) check_ink: Color32,
    pub(super) check_border: Color32,
    pub(super) input_bg: Color32,
    pub(super) input_border: Color32,
    pub(super) input_focus_border: Color32,
    pub(super) row_hover_bg: Color32,
    pub(super) row_hover_border: Color32,
    pub(super) pill_bg: Color32,
    pub(super) pill_hover_bg: Color32,
    pub(super) danger: Color32,
    pub(super) danger_soft: Color32,
    pub(super) danger_hover: Color32,
    pub(super) empty_icon: Color32,
    pub(super) empty_icon_soft: Color32,
    pub(super) strike_ink: Color32,
}

pub(super) fn todo_page_theme(_preset: DesktopSkinPreset, base: DesktopSkinPalette) -> TodoPageTheme {
    let input_bg = if base.is_dark {
        mix_rgb(base.surface, base.text_primary, 0.065)
    } else {
        base.stage_card
    };
    let input_border = mix_rgb(
        input_bg,
        base.text_primary,
        if base.is_dark { 0.14 } else { 0.12 },
    );

    let (check_fill, check_ink) = if base.is_dark {
        (
            Color32::from_rgb(0x7F, 0xDC, 0xA9),
            Color32::from_rgb(0x0F, 0x2B, 0x1D),
        )
    } else {
        (Color32::from_rgb(0x2F, 0x8B, 0x62), Color32::WHITE)
    };

    let accent = ensure_contrast_over(
        ensure_contrast_over(check_fill, base.surface, 4.5),
        input_bg,
        4.5,
    );
    let input_focus_border = mix_rgb(
        input_bg,
        accent,
        if base.is_dark { 0.56 } else { 0.62 },
    );
    let check_border = mix_rgb(
        base.surface,
        base.text_muted,
        if base.is_dark { 0.80 } else { 0.84 },
    );

    let row_hover_bg = if base.is_dark {
        mix_rgb(base.surface, base.text_primary, 0.075)
    } else {
        mix_rgb(base.surface, base.text_primary, 0.055)
    };
    let row_hover_border = mix_rgb(
        row_hover_bg,
        base.text_primary,
        if base.is_dark { 0.12 } else { 0.10 },
    );

    let pill_bg = mix_rgb(
        row_hover_bg,
        base.text_primary,
        if base.is_dark { 0.11 } else { 0.09 },
    );
    let pill_hover_bg = mix_rgb(
        row_hover_bg,
        base.text_primary,
        if base.is_dark { 0.19 } else { 0.16 },
    );

    let danger_soft = mix_rgb(
        row_hover_bg,
        base.coral,
        if base.is_dark { 0.22 } else { 0.14 },
    );
    let danger_hover = mix_rgb(
        row_hover_bg,
        base.coral,
        if base.is_dark { 0.34 } else { 0.22 },
    );
    let danger = ensure_contrast_over(
        ensure_contrast_over(base.coral, danger_soft, 4.5),
        danger_hover,
        4.5,
    );

    let empty_icon = mix_rgb(
        base.surface,
        base.text_muted,
        if base.is_dark { 0.58 } else { 0.66 },
    );
    let empty_icon_soft = mix_rgb(
        base.surface,
        base.text_muted,
        if base.is_dark { 0.34 } else { 0.42 },
    );
    let strike_ink = mix_rgb(base.surface, base.text_muted, 0.86);

    TodoPageTheme {
        primary: base.text_primary,
        secondary: base.text_secondary,
        muted: base.text_muted,
        accent,
        divider: base.hairline,
        check_fill,
        check_ink,
        check_border,
        input_bg,
        input_border,
        input_focus_border,
        row_hover_bg,
        row_hover_border,
        pill_bg,
        pill_hover_bg,
        danger,
        danger_soft,
        danger_hover,
        empty_icon,
        empty_icon_soft,
        strike_ink,
    }
}
