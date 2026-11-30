use crate::config::{DesktopSkinPreset, PawTab};
use crate::ui::island_paint::{effective_page_preset, page_domain_colors};
use crate::ui::theme::{ensure_contrast_over, mix_rgb, DesktopSkinPalette};
use eframe::egui::Color32;

#[derive(Clone, Copy)]
pub(super) struct MusicPageTheme {
    pub(super) text_primary: Color32,
    pub(super) text_secondary: Color32,
    pub(super) accent: Color32,
    pub(super) play_icon: Color32,
    pub(super) track: Color32,
    pub(super) thumb: Color32,
    pub(super) lyric_bg: Color32,
    pub(super) lyric_button_border: Color32,
    pub(super) cover_border: Color32,
}

const fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

pub(super) fn music_page_theme(preset: DesktopSkinPreset, base: DesktopSkinPalette) -> MusicPageTheme {
    use DesktopSkinPreset::*;
    let domain = page_domain_colors(PawTab::Music, &base);
    let preset = effective_page_preset(preset, &base);
    let design_accent = match preset {
        WarmPorcelain => rgb(0x923B59),
        ClassicBlack => rgb(0xD4B5EA),
        MistMica => rgb(0x3652C8),
        FluidCloud => rgb(0xF2D59B),
        _ => domain.accent,
    };
    let accent = ensure_contrast_over(design_accent, base.surface, 4.5);
    let ink = if base.is_dark { base.surface } else { Color32::WHITE };
    MusicPageTheme {
        text_primary: base.text_primary,
        text_secondary: base.text_secondary,
        accent,
        play_icon: ensure_contrast_over(ink, accent, 4.5),
        track: base.rail_track,
        thumb: if preset == MistMica || preset == FluidCloud { Color32::WHITE } else { accent },
        lyric_bg: mix_rgb(base.surface, accent, if base.is_dark { 0.18 } else { 0.08 }),
        lyric_button_border: if preset == FluidCloud { rgb(0xAE9A72) } else { Color32::TRANSPARENT },
        cover_border: mix_rgb(base.surface_elevated, base.stage_border, 0.48),
    }
}

#[derive(Clone, Copy)]
pub(super) struct MusicEmptyTheme {
    pub(super) sleeve_top: Color32,
    pub(super) sleeve_bottom: Color32,
    pub(super) sleeve_rim: Color32,
    pub(super) note: Color32,
    pub(super) lyric_text: Color32,
    pub(super) control_ink: Color32,
    pub(super) play_fill: Color32,
    pub(super) play_icon: Color32,
    pub(super) pill_fill: Color32,
    pub(super) track: Color32,
}

pub(super) fn music_empty_theme(preset: DesktopSkinPreset, base: DesktopSkinPalette) -> MusicEmptyTheme {
    use DesktopSkinPreset::*;
    let page = music_page_theme(preset, base);
    let (sleeve_top, sleeve_bottom, sleeve_rim, note) = match effective_page_preset(preset, &base) {
        MistMica => (rgb(0xE4EBF3), rgb(0xBFCDDD), rgb(0x95A6B8), rgb(0x4A6C9C)),
        ClassicBlack => (rgb(0x60616A), rgb(0x363740), rgb(0x9D91B1), rgb(0xDCD0FA)),
        WarmPorcelain => (rgb(0xEDD6CA), rgb(0xCEACA2), rgb(0xB48D82), rgb(0x754643)),
        FluidCloud => (rgb(0xE7E3DD), rgb(0xBBB6B1), rgb(0xB3A28A), rgb(0x826C50)),
        _ => {
            let bottom = mix_rgb(base.surface, page.accent, if base.is_dark { 0.24 } else { 0.20 });
            (
                mix_rgb(bottom, Color32::WHITE, if base.is_dark { 0.17 } else { 0.50 }),
                bottom,
                mix_rgb(bottom, page.text_primary, 0.31),
                page.accent,
            )
        }
    };
    let lyric_text = mix_rgb(base.surface, base.text_secondary, if base.is_dark { 0.64 } else { 0.72 });
    let control_ink = mix_rgb(base.surface, base.text_secondary, 0.36);
    let play_fill = mix_rgb(base.surface, base.text_secondary, if base.is_dark { 0.14 } else { 0.12 });
    let play_icon = mix_rgb(base.surface, base.text_secondary, 0.42);
    let pill_fill = mix_rgb(base.surface, base.text_secondary, if base.is_dark { 0.09 } else { 0.08 });
    let track = mix_rgb(base.surface, base.text_secondary, if base.is_dark { 0.13 } else { 0.11 });
    MusicEmptyTheme {
        sleeve_top,
        sleeve_bottom,
        sleeve_rim,
        note,
        lyric_text,
        control_ink,
        play_fill,
        play_icon,
        pill_fill,
        track,
    }
}
