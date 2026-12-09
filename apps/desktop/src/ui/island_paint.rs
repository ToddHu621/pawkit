//! 灵动岛原生语义调色板、双色调标题、全矢量图标图元与「流彩云境 FluidCloud」着色网格引擎。
//!
//! 设计原则：
//! - 全部图标采用纯几何矢量绘制（零字体符号依赖、零平台 Emoji 色差）；
//! - 领域语义色在深色皮肤（玄墨纯黑、夜幕暗璃、流彩云境）保留鲜明原生色相，
//!   在浅色皮肤（暖瓷奶霜、雪雾透璃、绯樱轻雾、黄昏暖琥、液态玻璃）自动校准至 WCAG AA (`>= 4.5:1`) 并匹配浅彩胶囊底；
//! - `FluidCloud` 提供与封面主色联动的中性微灰雾底、光标散光、播放头追光彗尾及 1 物理像素抗锯齿羽化网格。

use eframe::egui::Color32;

mod domain_colors;
mod fluid_cloud;
mod primitives;
#[cfg(test)]
mod tests;
mod weather_art;
mod weather_art_parts;
mod wireless_glyphs;

pub use domain_colors::{
    focus_break_domain_colors, page_domain_colors, sedentary_overdue_domain_colors,
    PageDomainColors,
};
pub(crate) use domain_colors::effective_page_preset;

pub use primitives::{
    paint_chair_icon, paint_check_icon, paint_checklist_icon, paint_chevron_btn,
    paint_clipboard_icon, paint_close_x, paint_droplet_icon, paint_dual_tone_title,
    paint_hold_pin_icon, paint_ios_bell_switch, paint_music_note_icon, paint_pencil_icon,
    paint_pin_icon, paint_play_pause_morph, paint_playback_bars, paint_plus_circle,
    paint_progress_ring, paint_reset_spin, paint_skip_triangles, paint_sliders_icon,
    paint_speaker_icon, paint_stopwatch_icon, paint_teacup_break, paint_tray_icon,
};

pub use wireless_glyphs::{paint_earbud_case_glyph, paint_wireless_device_glyph};

pub use weather_art::{
    paint_weather_hero_ambient_halo, paint_weather_illustration,
    paint_weather_illustration_animated,
};

pub use fluid_cloud::{with_active_fluid_cloud, FluidCloud, FLUID_NEUTRAL_RGB};

#[inline]
const fn rgb(r: u8, g: u8, b: u8) -> Color32 {
    Color32::from_rgb(r, g, b)
}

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
