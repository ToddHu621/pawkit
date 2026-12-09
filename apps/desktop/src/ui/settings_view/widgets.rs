//! Shared layout and painting primitives for settings cards.

mod base;
mod desktop_preview;
mod overview_controls;
mod studio_helpers;
mod theme_swatches;
mod v2_rows;
mod v3_expand;

pub(crate) use studio_helpers::{
    collapsible_drawer_header, paint_preview_notch_shell, render_installed_theme_pack_chips,
};

pub(in crate::ui) use base::{settings_card, settings_card_with_action};
pub(super) use base::{
    card_divider, danger_chip_button, date_field_with_validation, fixed_field_label,
    paint_hourly_water_bars, paint_paw_swatch_tile, reset_stage_to_corner, responsive_two_cols,
    setting_control_row, setting_switch_row,
};

pub(super) use v2_rows::{
    amber_tint, paint_row_icon, purple_tint, v2_alert_strip_row, v2_card_frame, v2_nav_row,
    v2_row_divider, v2_section_header, AlertRowAction, RowBadge, RowIcon,
};
#[allow(unused_imports)]
pub(super) use v2_rows::{v2_control_nav_row, v2_switch_nav_row};

pub(super) use v3_expand::{
    layout_ellipsized_line, v3_apply_locate_effect, v3_expand_body, v3_expand_control_row,
    v3_expand_header_row, v3_expand_switch_row, v3_inline_not_in_bag_banner, v3_plain_control_row,
    v3_plain_switch_row,
};
#[allow(unused_imports)]
pub(super) use v3_expand::{paint_chevron_down, v3_status_tile};

pub(super) use theme_swatches::render_overview_theme_swatches;

#[allow(unused_imports)]
pub(super) use overview_controls::render_capsule_quick_chips;
pub(super) use overview_controls::{
    overview_kpi_strip_card, overview_pine_slider, overview_reminder_row, overview_section_header,
    overview_toggle_grid_card, render_overview_capsule_chips_grid, OverviewKpiItem,
};

#[allow(unused_imports)]
pub(super) use desktop_preview::capsule_widget_preview_active;
pub(super) use desktop_preview::{render_overview_desktop_preview, OverviewPreviewData};
