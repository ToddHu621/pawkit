//! 性能监控分页的语义调色板（克制无边框仪表盘色彩体系，
//! 同时对深色 / 浅色 / 磨砂 / 液态玻璃等全部小兜皮肤严格做 WCAG 对比度护栏）。

use crate::ui::theme::{ensure_contrast_over, linear_premul, mix_rgb, DesktopSkinPalette};
use eframe::egui::Color32;

#[derive(Clone, Copy)]
pub(super) struct PerfPalette {
    pub value_ink: Color32,
    pub title_ink: Color32,
    pub sub_ink: Color32,
    pub muted_ink: Color32,
    pub divider: Color32,
    pub track_bg: Color32,
    pub well_bg: Color32,
    pub pill_track: Color32,
    pub pill_active: Color32,
    pub row_hover: Color32,
    pub tick_ink: Color32,
    pub cpu_accent: Color32,
    pub cpu_secondary: Color32,
    pub gpu_accent: Color32,
    pub ram_accent: Color32,
    pub net_dn: Color32,
    pub net_up: Color32,
    pub disk_accent: Color32,
    pub power_accent: Color32,
    pub warn_ink: Color32,
    pub danger_ink: Color32,
}

impl PerfPalette {
    pub(super) fn resolve(skin: &DesktopSkinPalette) -> Self {
        let base_surface = Color32::from_rgb(skin.surface.r(), skin.surface.g(), skin.surface.b());
        let effective_bg = if skin.is_dark {
            mix_rgb(
                base_surface,
                Color32::WHITE,
                if skin.is_frosted { 0.08 } else { 0.03 },
            )
        } else {
            mix_rgb(base_surface, Color32::WHITE, 0.56)
        };

        let value_ink = ensure_contrast_over(skin.text_primary, effective_bg, 5.8);
        let title_ink = ensure_contrast_over(skin.text_secondary, effective_bg, 4.5);
        let sub_ink = ensure_contrast_over(skin.text_secondary, effective_bg, 4.0);
        let muted_ink = linear_premul(title_ink, if skin.is_dark { 0.68 } else { 0.62 });

        let divider = linear_premul(
            skin.text_primary,
            if skin.is_dark { 0.10 } else { 0.09 },
        );
        let track_bg = linear_premul(
            if skin.is_dark { Color32::WHITE } else { Color32::BLACK },
            if skin.is_dark { 0.15 } else { 0.11 },
        );
        let well_bg = linear_premul(
            if skin.is_dark { Color32::WHITE } else { Color32::BLACK },
            if skin.is_dark { 0.095 } else { 0.075 },
        );
        let pill_track = linear_premul(
            if skin.is_dark { Color32::WHITE } else { Color32::BLACK },
            if skin.is_dark { 0.10 } else { 0.075 },
        );
        let pill_active = if skin.is_dark {
            linear_premul(Color32::WHITE, 0.22)
        } else {
            linear_premul(Color32::WHITE, 0.88)
        };
        let row_hover = linear_premul(
            if skin.is_dark { Color32::WHITE } else { Color32::BLACK },
            if skin.is_dark { 0.10 } else { 0.065 },
        );
        let tick_ink = linear_premul(
            if skin.is_dark { Color32::WHITE } else { value_ink },
            if skin.is_dark { 0.72 } else { 0.56 },
        );

        // 仪表盘高辨识语义色：CPU 电光蓝 + 副青、GPU 珊瑚粉、内存/硬盘青碧、下载蓝 / 上传青
        let cpu_raw = if skin.is_dark {
            Color32::from_rgb(38, 146, 255)
        } else {
            Color32::from_rgb(24, 108, 224)
        };
        let cpu_sec_raw = if skin.is_dark {
            Color32::from_rgb(76, 224, 218)
        } else {
            Color32::from_rgb(13, 148, 148)
        };
        let gpu_raw = if skin.is_dark {
            Color32::from_rgb(255, 130, 162)
        } else {
            Color32::from_rgb(220, 62, 108)
        };
        let ram_raw = if skin.is_dark {
            Color32::from_rgb(78, 220, 214)
        } else {
            Color32::from_rgb(14, 146, 138)
        };
        let warn_raw = if skin.is_dark {
            Color32::from_rgb(251, 186, 62)
        } else {
            Color32::from_rgb(198, 106, 12)
        };
        let danger_raw = if skin.is_dark {
            Color32::from_rgb(248, 113, 113)
        } else {
            Color32::from_rgb(215, 48, 48)
        };

        let cpu_accent = ensure_contrast_over(cpu_raw, effective_bg, 3.6);
        let cpu_secondary = ensure_contrast_over(cpu_sec_raw, effective_bg, 3.6);
        let gpu_accent = ensure_contrast_over(gpu_raw, effective_bg, 3.6);
        let ram_accent = ensure_contrast_over(ram_raw, effective_bg, 3.6);
        let net_dn = ensure_contrast_over(cpu_raw, effective_bg, 4.0);
        let net_up = ensure_contrast_over(ram_raw, effective_bg, 4.0);
        let disk_accent = ram_accent;
        let power_accent = cpu_accent;
        let warn_ink = ensure_contrast_over(warn_raw, effective_bg, 4.2);
        let danger_ink = ensure_contrast_over(danger_raw, effective_bg, 4.2);

        Self {
            value_ink,
            title_ink,
            sub_ink,
            muted_ink,
            divider,
            track_bg,
            well_bg,
            pill_track,
            pill_active,
            row_hover,
            tick_ink,
            cpu_accent,
            cpu_secondary,
            gpu_accent,
            ram_accent,
            net_dn,
            net_up,
            disk_accent,
            power_accent,
            warn_ink,
            danger_ink,
        }
    }

    pub(super) fn load_color(&self, base: Color32, frac: Option<f32>) -> Color32 {
        match frac {
            Some(v) if v >= 0.88 => self.danger_ink,
            Some(v) if v >= 0.74 => self.warn_ink,
            _ => base,
        }
    }

    pub(super) fn temp_color(&self, temp_c: f32) -> Color32 {
        if temp_c >= 88.0 {
            self.danger_ink
        } else if temp_c >= 75.0 {
            self.warn_ink
        } else {
            self.sub_ink
        }
    }
}
