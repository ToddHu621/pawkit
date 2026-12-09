//! 奶油燕麦与海豹布偶配色体系（Cream / Oatmeal / Caramel / Ragdoll Sapphire / Sage Yarn）、
//! 设置窗口双色主题（奶油暖光 & 暖咖夜色）、定制开关/步进器/分段组件与零拷贝系统三档字体装载。

use eframe::egui::Color32;

// ==================== 进宝透明舞台专属高对比暖瓷色板 ====================
pub const CREAM_CARD: Color32 = Color32::from_rgb(255, 255, 255);
pub const OATMEAL_BG: Color32 = Color32::from_rgb(246, 245, 243);
pub const WARM_SURFACE: Color32 = Color32::from_rgb(241, 239, 235);
pub const WARM_HOVER: Color32 = Color32::from_rgb(231, 228, 222);
pub const BORDER_SOFT: Color32 = Color32::from_rgb(220, 216, 209);
pub const COCOA_TEXT: Color32 = Color32::from_rgb(29, 27, 26);
pub const MUTED_TEXT: Color32 = Color32::from_rgb(96, 90, 84);

pub const CARAMEL: Color32 = Color32::from_rgb(210, 116, 44);
pub const CARAMEL_HOVER: Color32 = Color32::from_rgb(190, 100, 34);
pub const CARAMEL_LIGHT: Color32 = Color32::from_rgb(253, 241, 228);

pub const SAPPHIRE: Color32 = Color32::from_rgb(42, 122, 212);
pub const SAPPHIRE_LIGHT: Color32 = Color32::from_rgb(234, 243, 254);

pub const SAGE: Color32 = Color32::from_rgb(56, 146, 94);
pub const SAGE_LIGHT: Color32 = Color32::from_rgb(233, 246, 238);

pub const CORAL_WARN: Color32 = Color32::from_rgb(212, 68, 62);
pub const CORAL_LIGHT: Color32 = Color32::from_rgb(253, 236, 235);

pub(crate) mod controls;
mod fonts;
mod glass;
mod icons;
mod palettes;
#[cfg(test)]
mod tests;
pub mod typography;

pub use controls::{
    active_drawer_scale, animated_switch, chip_button, hhmm_stepper, number_stepper,
    paint_selection_check_badge, pill_action_button, segmented_control, set_active_drawer_scale,
    settings_dropdown, settings_primary_button, status_pill, status_pill_clamped,
    themed_chip_button,
};
pub(crate) use controls::{number_stepper_with_decimals, switch_response};

pub use fonts::{
    apply_base_text_styles, commit_card_shadow, commit_notch_shadow, font, install_fonts_and_theme,
    paint_crisp_galley, paw_font, paw_mono_font, readable_font_size, reserve_card_shadow,
    settings_font, settings_mono_font, soft_card_shadow, stage_font, stage_ui_scale, Weight,
};
pub(crate) use fonts::{compact_clock_font, compact_music_font};
pub use typography::{
    display_unit_font, sfont, sfont_w, tfont, tfont_w, tformat, tformat_w, tjob, type_spec,
    Surface, TypeRole, TypeSpec,
};
pub(crate) use typography::family_for_weight;

pub use glass::{
    begin_glass_blur_frame, build_ios26_fresnel_rim_mesh, build_liquid_glass_shell_shapes,
    build_liquid_glass_shell_shapes_ex, build_live_liquid_glass_shell_shapes,
    build_live_liquid_glass_shell_shapes_with_light, build_live_notch_shell_shapes,
    build_live_notch_shell_shapes_with_light, build_rounded_vgrad_mesh, has_live_glass_blur,
    paint_brand_paw_badge, paint_desktop_panel_decor, paint_ios26_glass_droplet,
    paint_liquid_glass_card, paint_liquid_glass_shell, paint_liquid_hairline,
    paint_sphere_ambient_status, paint_theme_header_paw, paint_vertical_hairline,
    record_glass_blur_piece, record_notch_glass_blur_pieces, set_live_glass_blur,
    step_liquid_glass_dynamics, take_glass_blur_pieces, LiquidGlassLightState,
};
pub(crate) use glass::{
    paint_top_island_shell, paint_top_island_shell_with_light, paint_top_notch_shell,
    paint_top_notch_shell_with_light,
};

pub use icons::{
    app_viewport_icon, brand_logo_texture, damped_bell_swing, event_icon_colors,
    paint_fabric_paw_cushion, paint_mode_illustration, paint_nav_icon, paint_paw_icon,
    paint_search_icon, paint_semantic_event_badge, paint_sphere_charge_ring, paint_swinging_bell,
    paint_treasure_bag_cushion, paint_treasure_bag_cushion_rotated, PawBagIcon, PawCushionStyle,
};
#[allow(unused_imports)]
pub(crate) use icons::paint_chair_glyph;

pub use palettes::{
    active_desktop_skin, active_paw_color, audit_color_contrast, color32_to_paw_color,
    cream_visuals, ensure_contrast_over, is_custom_theme_active, paw_color_to_color32,
    relative_luminance, resolve_effective_desktop_skin, set_active_paw_color,
    set_custom_theme_override, set_desktop_skin, settings_scoped_style, system_prefers_dark,
    validate_custom_paw_hex, wcag_contrast, wcag_contrast_ratio, DesktopSkinPalette,
    SettingsPalette, PAW_PRESET_COLORS,
};
pub(crate) use palettes::{linear_premul, linear_scale_alpha, mix_rgb};
