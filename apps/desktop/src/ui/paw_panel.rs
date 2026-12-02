//! 猫爪软垫桌面入口与多功能陪伴面板：
//! - 布艺猫爪软垫按钮（5 款精选预设 + 自定义色，自适应深浅桌面柔边与减少动画模式）
//! - 播放中猫爪旁精简音乐/歌词栏（LyricOrTitle / SingleLineLyric / Hidden，无音乐自动隐藏）
//! - 可展开自定义百宝袋（支持按需开启页面、顶部切页与自适应尺寸），严格注册命中矩形屏蔽宠物误触
//! - 统一支持猫旁跟随（`BesideCat`）与屏幕顶部固定（`TopFixed`）双锚定模式

use crate::assist::calendar::{CalendarConnectionStatus, CalendarSnapshot};
use crate::assist::lyrics::{LyricsSnapshot, SyncState};
use crate::assist::mail_otp::OtpDelivery;
use crate::assist::messenger::{MessengerClient, UnreadItem};
use crate::assist::safe_clipboard::{
    classify_clip_text, copy_from_history, preview_single_line, ClipKind,
    SafeClipboardService,
};
use crate::assist::{drag_file_out, open_file_or_reveal};
use crate::care::reminders::{
    active_valid_reminders, CalendarEventPhase, DEFAULT_SNOOZE_SECS,
};
use crate::care::{Pomodoro, WeatherPairSnapshot};
use crate::config::{
    DailyState, EdgeDock, PawAnchorMode, PawMusicBarMode, PawTab, PawTopShape, PawVisibility,
    PersistedReminderKind, Settings, TodoEdit,
};
use crate::pet::touch_deform::AlphaMask128;
use crate::shell::env_sense::{MediaSnapshot, MediaTransport};
use crate::shell::native_stage::{
    DesktopPawLayout, PawPanelPlacement, TopFixedPlacement,
};
use crate::shell::paw_physics::PawPressKind;
use crate::ui::motion::{
    animate_count_up, ease_out_cubic, magnetic_pull_offset,
    paint_border_beam, paint_horizontal_edge_fade, paint_odometer_clock,
    poll_one_shot, smoothstep, stagger_item_scope, step_spring_1d, step_stagger_group,
    trigger_one_shot, SpringPreset,
};
use crate::ui::stage_view::{BubbleAction, BubbleKind, SpeechBubble, StageCommand};
use crate::ui::theme::{
    active_desktop_skin, active_drawer_scale, apply_base_text_styles,
    build_live_liquid_glass_shell_shapes, chip_button, commit_card_shadow,
    damped_bell_swing, ensure_contrast_over, event_icon_colors, mix_rgb,
    paint_crisp_galley, paint_desktop_panel_decor, paint_liquid_glass_shell,
    paint_paw_icon, paint_semantic_event_badge,
    paint_sphere_ambient_status, paint_sphere_charge_ring, paint_swinging_bell,
    paint_treasure_bag_cushion, paint_treasure_bag_cushion_rotated,
    reserve_card_shadow, resolve_effective_desktop_skin, set_active_drawer_scale, set_desktop_skin,
    soft_card_shadow, stage_ui_scale, system_prefers_dark, tfont, DesktopSkinPalette,
    PawBagIcon, PawCushionStyle, Surface, TypeRole, Weight,
};
use chrono::{DateTime, Local, Timelike};
use eframe::egui::{
    self, text::LayoutJob, Color32, ColorImage, CornerRadius, CursorIcon, FontId, Id,
    Key, Order, Pos2, Rect, Sense, Stroke, StrokeKind, TextFormat, TextureHandle, TextureOptions,
    Vec2,
};
use std::time::{Duration, Instant};

pub(crate) mod ai_quota_tab;
pub(crate) mod ai_sessions_tab;
mod bag_events;
mod calendar_tab;
mod clipboard_tab;
mod daily_tabs;
mod desktop;
mod focus_theme;
mod icons;
mod layout;
pub(crate) mod mail_tab;
mod music_empty;
mod music_tab;
mod music_theme;
mod notices;
pub(crate) mod plugin_tab;
mod sedentary_theme;
mod shelf_tab;
mod sizing;
pub(crate) mod stock_tab;
mod tab_helpers;
mod todo_tab;
mod todo_theme;
pub mod toolbox_tab;
pub(crate) mod top;
pub(crate) use top::pick_capsule_wireless_devices;
mod water_tab;
mod weather_forecast;
mod weather_tab;
mod weather_theme;
pub(crate) mod wireless_tab;
mod workbench;

/// Compatibility re-exports for sibling tabs (`ai_quota_tab`, `clipboard_tab`).
mod assistant_tabs {
    pub(super) use super::tab_helpers::{
        fit_single_line_galley, mix_tint, paint_dashed_rounded_rect, paint_sparkle_4pt,
    };
}

pub use bag_events::{
    resolve_paw_bag_summary, resolve_paw_bag_summary_with_reminders, PawBagAction,
    PawBagPendingItem, PawBagSummary,
};
#[allow(unused_imports)]
pub(crate) use bag_events::resolve_pending_reminder_summary;
pub(crate) use icons::paint_tab_vector_icon;
pub use workbench::{
    build_visual_pages, step_visual_page, visual_pages_for, VisualPage,
};

use bag_events::is_quick_health_notice;
use desktop::sphere_ambient_params;
use layout::{choose_beside_panel_placement, compute_beside_paw_center};
use tab_helpers::{panel_borderless_chip, paw_primary_button};
use todo_tab::TodoComposer;
use workbench::workbench_text;

const PANEL_WHEEL_OWNED_KEY: &str = "peeko_panel_wheel_owned";

pub(super) fn clear_panel_wheel_owned(ctx: &egui::Context) {
    ctx.data_mut(|d| d.insert_temp(Id::new(PANEL_WHEEL_OWNED_KEY), false));
}

pub(super) fn mark_panel_wheel_owned(ctx: &egui::Context) {
    ctx.data_mut(|d| d.insert_temp(Id::new(PANEL_WHEEL_OWNED_KEY), true));
}

pub(super) fn is_panel_wheel_owned(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<bool>(Id::new(PANEL_WHEEL_OWNED_KEY)))
        .unwrap_or(false)
}

pub fn set_active_mail_status(
    ctx: &egui::Context,
    snap: &crate::assist::mail_otp::MailStatusSnapshot,
) {
    ctx.data_mut(|d| d.insert_temp(Id::new("peeko_active_mail_status"), snap.clone()));
}

pub(super) fn active_mail_status(
    ctx: &egui::Context,
) -> Option<crate::assist::mail_otp::MailStatusSnapshot> {
    ctx.data(|d| d.get_temp(Id::new("peeko_active_mail_status")))
}

pub fn set_active_bt_devices(
    ctx: &egui::Context,
    devices: &[crate::assist::bluetooth::BtDevice],
) {
    ctx.data_mut(|d| d.insert_temp(Id::new("peeko_active_bt_devices"), devices.to_vec()));
}

pub(super) fn active_bt_devices(ctx: &egui::Context) -> Vec<crate::assist::bluetooth::BtDevice> {
    ctx.data(|d| d.get_temp(Id::new("peeko_active_bt_devices")))
        .unwrap_or_default()
}

pub fn set_active_system_battery(ctx: &egui::Context, bat: Option<(u8, bool)>) {
    ctx.data_mut(|d| d.insert_temp(Id::new("peeko_active_system_battery"), bat));
}

pub(crate) fn active_system_battery(ctx: &egui::Context) -> Option<(u8, bool)> {
    ctx.data(|d| d.get_temp::<Option<(u8, bool)>>(Id::new("peeko_active_system_battery")))
        .flatten()
}

pub(crate) fn set_active_privacy_usage(
    ctx: &egui::Context,
    usage: crate::shell::system_status::PrivacyUsage,
) {
    ctx.data_mut(|d| d.insert_temp(Id::new("peeko_active_privacy_usage"), usage));
}

pub(crate) fn active_privacy_usage(
    ctx: &egui::Context,
) -> crate::shell::system_status::PrivacyUsage {
    ctx.data(|d| d.get_temp(Id::new("peeko_active_privacy_usage")))
        .unwrap_or_default()
}

pub struct PawDesktopInput<'a> {
    pub now: DateTime<Local>,
    pub settings: &'a Settings,
    pub daily: &'a mut DailyState,
    pub pomo: Pomodoro,
    pub sedentary_secs: f64,
    pub weather: &'a WeatherPairSnapshot,
    pub clip_svc: &'a SafeClipboardService,
    pub recent_otps: &'a [OtpDelivery],
    pub media: Option<&'a MediaSnapshot>,
    pub lyrics: Option<&'a LyricsSnapshot>,
    pub calendar: Option<&'a CalendarSnapshot>,
    pub unreads: &'a [UnreadItem],
    pub active_bubble_kind: Option<BubbleKind>,
    pub floating_owns_paw: bool,
    pub gesture_owns_click: bool,
    pub stage_bounds: Rect,
    pub cat_win_x: f32,
    pub cat_world_x: f32,
    pub cam_shift: Vec2,
    pub cat_rect: Rect,
    pub visible_cat_rect: Rect,
    pub cat_mask_rect: Rect,
    pub cat_mask: &'a AlphaMask128,
    pub dock_paw_anchor: Option<Pos2>,
    pub roll_clearance: bool,
    pub cat_at_rest: bool,
    pub ground_in_win: f32,
    pub docked: Option<EdgeDock>,
    pub near_cat: bool,
    pub paw_avoid_rects: &'a [Rect],
    pub desktop_paw_layout: Option<DesktopPawLayout>,
    pub approaching_right_edge: bool,
    pub work_area_px: Option<(i32, i32, i32, i32)>,
    pub ppp: f32,
    pub cursor_in_window: Option<Pos2>,
    pub pointer_pressed: bool,
    pub pointer_down: bool,
    pub hover_suppressed: bool,
    pub dt_anim: f32,
    pub life_time: f32,
    pub ui_s: f32,
}

pub struct TopFixedPawInput<'a> {
    pub now: DateTime<Local>,
    pub settings: &'a Settings,
    pub daily: &'a mut DailyState,
    pub pomo: Pomodoro,
    pub sedentary_secs: f64,
    pub weather: &'a WeatherPairSnapshot,
    pub clip_svc: &'a SafeClipboardService,
    pub recent_otps: &'a [OtpDelivery],
    pub media: Option<&'a MediaSnapshot>,
    pub lyrics: Option<&'a LyricsSnapshot>,
    pub calendar: Option<&'a CalendarSnapshot>,
    pub unreads: &'a [UnreadItem],
    pub active_bubble_kind: Option<BubbleKind>,
    pub gesture_owns_click: bool,
    pub is_top_fixed_mode: bool,
    pub top_presents: bool,
    pub placement: TopFixedPlacement,
    pub cursor_in_window: Option<Pos2>,
    pub pointer_pressed: bool,
    pub pointer_down: bool,
    pub dt_anim: f32,
    pub life_time: f32,
}

#[derive(Default)]
pub struct PawFrameOutput {
    pub interactive_rects: Vec<Rect>,
    /// 仅并入窗口可视区域（HRGN）以防贴顶刘海外翻凹肩被裁剪，绝不扩展点击命中。
    pub visual_extra_rects: Vec<Rect>,
    pub pointer_over_paw_ui: bool,
    pub editing_text: bool,
    pub animating: bool,
    pub dismiss_press_latch: bool,
    pub paw_pressed_center_win: Option<Pos2>,
    pub paw_press_origin_win: Option<Pos2>,
    pub paw_pressed_kind: Option<PawPressKind>,
    pub commands: Vec<StageCommand>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum MusicDragAxis {
    Horizontal,
    Vertical,
}

#[derive(Clone, Copy)]
struct BesidePawMotion {
    dock: Option<EdgeDock>,
    offset_px: Vec2,
    ppp: f32,
    alpha: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AiSubTab {
    #[default]
    Quota,
    Sessions,
}

pub(super) fn ai_sessions_is_active(settings: &Settings) -> bool {
    settings.ai_sessions.enabled && !settings.disabled_plugins.contains("ai-sessions")
}

pub(super) fn ai_quota_is_active(settings: &Settings) -> bool {
    settings.ai_quota.enabled && !settings.disabled_plugins.contains("ai-quota")
}

/// 返回快照中用户选定（或默认最低剩余）配额窗口对应的重置时间戳，无窗口时返回 `None`。
pub(crate) fn ai_account_selected_reset_ts(
    snap: &crate::assist::ai_quota::AiAccountSnapshot,
    selected_label: Option<&str>,
) -> Option<i64> {
    snap.selected_or_critical_window(selected_label)
        .and_then(|w| w.reset_at_ts)
}

/// 返回快照中剩余比例最低的配额窗口对应的重置时间戳（与 `primary_remaining_pct` 判定口径一致，无窗口时返回 `None`）。
#[allow(dead_code)]
pub(crate) fn ai_account_critical_reset_ts(
    snap: &crate::assist::ai_quota::AiAccountSnapshot,
) -> Option<i64> {
    ai_account_selected_reset_ts(snap, None)
}

/// 判断低额度确认时记录的窗口重置时间戳与当前快照是否已跨入新周期（10 分钟容差吸收 `now_ts + reset_after_seconds` 抖动）。
pub(crate) fn ai_reset_window_changed(acked: Option<i64>, current: Option<i64>) -> bool {
    matches!((acked, current), (Some(a), Some(c)) if a.abs_diff(c) > 600)
}

pub(crate) fn is_ai_low_quota_acked_in_map(
    acked: &std::collections::HashMap<String, Option<i64>>,
    account_id: &str,
    current_reset_ts: Option<i64>,
) -> bool {
    acked
        .get(account_id)
        .is_some_and(|&acked_ts| !ai_reset_window_changed(acked_ts, current_reset_ts))
}

pub struct PawPanelState {
    pub open: bool,
    pub active_tab: PawTab,
    has_opened_once: bool,
    pub active_plugin_id: Option<String>,
    plugin_panels: Vec<pawkit_core::PluginPanelSnapshot>,
    plugin_capsules: Vec<(String, pawkit_core::CapsuleSummary)>,
    pub temp_unlisted_tab: Option<PawTab>,
    pub reminders_page_open: bool,
    pub notice_popover_open: bool,
    notice_popover_item: Option<String>,
    pub show_context_menu: bool,
    pub pending_charge_ratio: Option<f32>,
    pub aiming_ring_active: bool,
    pub drag_dock_hint: Option<&'static str>,
    pub top_capsule_morph_t: Option<f32>,
    pub top_avoid_overlap: bool,
    pub top_avoid_slim_t: f32,
    pub near_cat_return_glow: bool,
    pub sphere_spin_rad: f32,
    pub pending_capsule_slot_tab: Option<PawTab>,
    pub lyrics_expanded: bool,
    pub lyrics_manual_scroll: bool,
    pub todo_draft: String,
    pub todo_repeat_mask: u8,
    todo_composer: TodoComposer,
    todo_repeat_open: bool,
    todo_focus_input: bool,
    pub(super) todo_remind_time: String,
    pub(super) todo_nag: bool,
    pub(super) todo_time_open: bool,
    pub(super) todo_templates_open: bool,
    weather_home: bool,
    clipboard_tab: clipboard_tab::ClipboardTab,
    shelf_tab: shelf_tab::ShelfTab,
    pub water_beads_view: bool,
    sedentary_stand_recorded: bool,
    focus_break_selected: bool,
    pub paw_alpha: f32,
    pub hover_t: f32,
    pub top_paw_alpha: f32,
    pub top_hover_t: f32,
    pub panel_t: f32,
    pub hover_grace: f32,
    pub current_panel_size_pt: Option<Vec2>,
    pub(crate) taskbar_capsule_max_w_pt: Option<f32>,
    pub(crate) last_desired_capsule_w_pt: f32,
    pub(crate) top_latched_canvas_w_pt: Option<f32>,
    measured_tab_panel_h: Option<(PawTab, u16, f32)>,
    measured_tab_panel_h_cache: std::collections::HashMap<(PawTab, u16), f32>,
    measured_panel_layout_key: Option<(u16, u16, bool)>,
    opened_from_strip: bool,
    last_track_key: String,
    music_seek_preview: Option<(String, f64, Instant)>,
    pub music_volume_open: bool,
    music_lyrics_open: bool,
    music_volume_ui: Option<(u32, bool)>,
    music_volume_quiet_until: Option<Instant>,
    music_gesture_origin: Option<Pos2>,
    music_gesture_axis: Option<MusicDragAxis>,
    music_gesture_vol_start: u32,
    music_gesture_hud: Option<String>,
    music_gesture_trail: Vec<Pos2>,
    dragging_top_paw: bool,
    top_drag_grab_offset_x: f32,
    pressed_top_messenger: Option<PawBagAction>,
    pub(crate) bag_is_presenting: bool,
    pub(crate) reminders_managed: bool,
    retained_notices: Vec<PawBagPendingItem>,
    retained_notice_day: Option<chrono::NaiveDate>,
    routed_popover_stamp: Option<Instant>,
    routed_popover_open: bool,
    pub(crate) reminder_dispatch_key: Option<String>,
    handled_calendar: Vec<String>,
    snoozed_calendar: Vec<(String, i64)>,
    cover_cache: Option<(String, TextureHandle)>,
    synced_bubble_notice: Option<PawBagPendingItem>,
    seen_notice_keys: Vec<String>,
    live_notice_key: Option<String>,
    live_notice_remaining: f32,
    live_notice_elapsed: f32,
    bell_swing_elapsed: f32,
    capsule_anim_w: f32,
    capsule_anim_w_vel: f32,
    top_avoid_slim_vel: f32,
    panel_vel: f32,
    #[allow(dead_code)]
    nav_pill_x: Option<f32>,
    #[allow(dead_code)]
    nav_pill_w: Option<f32>,
    open_generation: u64,
    last_water_cups: Option<u32>,
    last_pomo_focusing: bool,
    top_hover_dwell: f32,
    pub opened_by_hover: bool,
    pinned_open: bool,
    pointer_entered_open_panel: bool,
    hover_leave_grace: f32,
    hover_rearm_needed: bool,
    last_paw_rect: Option<Rect>,
    beside_paw: Option<BesidePawMotion>,
    last_panel_rect: Option<Rect>,
    last_bar_rect: Option<Rect>,
    last_popover_rect: Option<Rect>,
    last_visibility: Option<PawVisibility>,
    top_last_paw_rect: Option<Rect>,
    top_last_panel_rect: Option<Rect>,
    top_last_bar_rect: Option<Rect>,
    top_last_popover_rect: Option<Rect>,
    top_last_ctx_menu_rect: Option<Rect>,
    top_last_visibility: Option<PawVisibility>,
    pub ai_quota_snapshot: Option<crate::assist::ai_quota::AiQuotaStateSnapshot>,
    pub(super) ai_selected_window_by_account: std::collections::HashMap<String, String>,
    ai_low_quota_acked: std::collections::HashMap<String, Option<i64>>,
    ai_session_completed_acked: std::collections::HashMap<String, i64>,
    pub(crate) ai_refresh_feedback_until: Option<Instant>,
    pub ai_sessions_snapshot: Option<std::sync::Arc<crate::assist::ai_sessions::AgentSessionSnapshot>>,
    pub ai_subtab: AiSubTab,
    ai_subtab_user_chosen: bool,
    pub ai_session_provider_filter: Option<crate::assist::ai_sessions::AgentProvider>,
    pub ai_session_jump_feedback: Option<(String, String, std::time::Instant)>,
    pub(super) stock_snapshot: Option<std::sync::Arc<crate::assist::stock_watch::StockStateSnapshot>>,
    pub(crate) stock_state: stock_tab::StockTabUiState,
    pub toolbox_state: toolbox_tab::ToolboxUiState,
    pub wireless_focus_id: Option<String>,
    pub(crate) revealed_otp_key: Option<String>,
    pub(super) weather_solar_open: bool,
    #[allow(dead_code)]
    pub(super) weather_solar_opened_at: f64,
    #[allow(dead_code)]
    pub(super) calendar_view_month: Option<chrono::NaiveDate>,
    #[allow(dead_code)]
    pub(super) calendar_selected_day: Option<chrono::NaiveDate>,
    #[allow(dead_code)]
    pub(super) calendar_show_ended: bool,
    pub(super) calendar_composer_open: bool,
    pub(super) page_dot_widths: Vec<f32>,
    pub pure_capsule_mode: bool,
    last_press_was_paw_orb: bool,
    last_paw_orb_click_at: Option<Instant>,
    pub(super) hover_shrink_guard_rect: Option<Rect>,
    pub(super) prev_open_panel_rect: Option<Rect>,
    pub(super) panel_shrink_guard_age: f32,
    pub(super) slim_wake_hover_cooldown: f32,
}

impl Default for PawPanelState {
    fn default() -> Self {
        Self {
            open: false,
            active_tab: PawTab::Music,
            has_opened_once: false,
            active_plugin_id: None,
            plugin_panels: Vec::new(),
            plugin_capsules: Vec::new(),
            temp_unlisted_tab: None,
            reminders_page_open: false,
            notice_popover_open: false,
            notice_popover_item: None,
            show_context_menu: false,
            pending_charge_ratio: None,
            aiming_ring_active: false,
            drag_dock_hint: None,
            top_capsule_morph_t: None,
            top_avoid_overlap: false,
            top_avoid_slim_t: 0.0,
            near_cat_return_glow: false,
            sphere_spin_rad: 0.0,
            pending_capsule_slot_tab: None,
            lyrics_expanded: false,
            lyrics_manual_scroll: false,
            todo_draft: String::new(),
            todo_repeat_mask: 0,
            todo_composer: TodoComposer::default(),
            todo_repeat_open: false,
            todo_focus_input: false,
            todo_remind_time: String::new(),
            todo_nag: false,
            todo_time_open: false,
            todo_templates_open: false,
            weather_home: false,
            clipboard_tab: clipboard_tab::ClipboardTab::default(),
            shelf_tab: shelf_tab::ShelfTab::default(),
            water_beads_view: false,
            sedentary_stand_recorded: false,
            focus_break_selected: false,
            paw_alpha: 1.0,
            hover_t: 0.0,
            top_paw_alpha: 1.0,
            top_hover_t: 0.0,
            panel_t: 0.0,
            hover_grace: 0.0,
            current_panel_size_pt: None,
            taskbar_capsule_max_w_pt: None,
            last_desired_capsule_w_pt: 0.0,
            top_latched_canvas_w_pt: None,
            measured_tab_panel_h: None,
            measured_tab_panel_h_cache: std::collections::HashMap::new(),
            measured_panel_layout_key: None,
            opened_from_strip: false,
            last_track_key: String::new(),
            music_seek_preview: None,
            music_volume_open: false,
            music_lyrics_open: false,
            music_volume_ui: None,
            music_volume_quiet_until: None,
            music_gesture_origin: None,
            music_gesture_axis: None,
            music_gesture_vol_start: 60,
            music_gesture_hud: None,
            music_gesture_trail: Vec::new(),
            dragging_top_paw: false,
            top_drag_grab_offset_x: 0.0,
            pressed_top_messenger: None,
            bag_is_presenting: false,
            reminders_managed: false,
            retained_notices: Vec::new(),
            retained_notice_day: None,
            routed_popover_stamp: None,
            routed_popover_open: false,
            reminder_dispatch_key: None,
            handled_calendar: Vec::new(),
            snoozed_calendar: Vec::new(),
            cover_cache: None,
            synced_bubble_notice: None,
            seen_notice_keys: Vec::new(),
            live_notice_key: None,
            live_notice_remaining: 0.0,
            live_notice_elapsed: 0.0,
            bell_swing_elapsed: 10.0,
            capsule_anim_w: 0.0,
            capsule_anim_w_vel: 0.0,
            top_avoid_slim_vel: 0.0,
            panel_vel: 0.0,
            nav_pill_x: None,
            nav_pill_w: None,
            open_generation: 0,
            last_water_cups: None,
            last_pomo_focusing: false,
            top_hover_dwell: 0.0,
            opened_by_hover: false,
            pinned_open: false,
            pointer_entered_open_panel: false,
            hover_leave_grace: 0.0,
            hover_rearm_needed: false,
            last_paw_rect: None,
            beside_paw: None,
            last_panel_rect: None,
            last_bar_rect: None,
            last_popover_rect: None,
            last_visibility: None,
            top_last_paw_rect: None,
            top_last_panel_rect: None,
            top_last_bar_rect: None,
            top_last_popover_rect: None,
            top_last_ctx_menu_rect: None,
            top_last_visibility: None,
            ai_quota_snapshot: None,
            ai_selected_window_by_account: std::collections::HashMap::new(),
            ai_low_quota_acked: std::collections::HashMap::new(),
            ai_session_completed_acked: std::collections::HashMap::new(),
            ai_refresh_feedback_until: None,
            ai_sessions_snapshot: None,
            ai_subtab: AiSubTab::default(),
            ai_subtab_user_chosen: false,
            ai_session_provider_filter: None,
            ai_session_jump_feedback: None,
            stock_snapshot: None,
            stock_state: stock_tab::StockTabUiState::default(),
            toolbox_state: toolbox_tab::ToolboxUiState::default(),
            wireless_focus_id: None,
            revealed_otp_key: None,
            weather_solar_open: false,
            weather_solar_opened_at: 0.0,
            calendar_view_month: None,
            calendar_selected_day: None,
            calendar_show_ended: false,
            calendar_composer_open: false,
            page_dot_widths: Vec::new(),
            pure_capsule_mode: false,
            last_press_was_paw_orb: false,
            last_paw_orb_click_at: None,
            hover_shrink_guard_rect: None,
            prev_open_panel_rect: None,
            panel_shrink_guard_age: 0.0,
            slim_wake_hover_cooldown: 0.0,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct TopPanelReveal {
    pub(super) capsule: Rect,
    pub(super) progress: f32,
    pub(super) is_notch: bool,
    pub(super) notch_flare: f32,
    pub(super) notch_flare_h: f32,
}

impl TopPanelReveal {
    pub(super) fn bounds(self, panel: Rect) -> Rect {
        Rect::from_min_max(
            self.capsule.min + (panel.min - self.capsule.min) * self.progress,
            self.capsule.max + (panel.max - self.capsule.max) * self.progress,
        )
    }

    pub(super) fn radius(self, panel_radius: f32) -> f32 {
        let start_r = if self.is_notch {
            crate::ui::notch_shape::NOTCH_COLLAPSED_RADIUS.min(self.capsule.height() * 0.5)
        } else {
            self.capsule.height() * 0.5
        };
        egui::lerp(start_r..=panel_radius, self.progress)
    }
}

impl PawPanelState {
    pub fn is_panel_morphing(&self) -> bool {
        (self.panel_t > 0.002 && self.panel_t < 0.998)
            || self.panel_vel.abs() > 0.02
            || self.capsule_anim_w_vel.abs() > 0.25
            || self.top_avoid_slim_vel.abs() > 0.02
    }

    pub fn desired_top_capsule_width_pt(&self) -> f32 {
        self.last_desired_capsule_w_pt.max(self.capsule_anim_w)
    }

    pub(crate) fn is_top_panel_expanding_or_open(&self) -> bool {
        self.open
            || self.panel_t > 0.002
            || self.panel_vel.abs() > 0.02
            || self.notice_popover_open
            || self.show_context_menu
    }

    pub(crate) fn is_capsule_width_animating(&self) -> bool {
        self.capsule_anim_w_vel.abs() > 0.25
            || (self.capsule_anim_w - self.last_desired_capsule_w_pt).abs() > 1.0
    }

    pub fn collapse_for_pure_mode(&mut self) {
        self.open = false;
        self.pinned_open = false;
        self.active_plugin_id = None;
        self.opened_by_hover = false;
        self.pointer_entered_open_panel = false;
        self.notice_popover_open = false;
        self.show_context_menu = false;
        self.reminders_page_open = false;
        self.ai_session_provider_filter = None;
        self.live_notice_key = None;
        self.live_notice_remaining = 0.0;
        self.top_hover_dwell = 0.0;
        self.hover_rearm_needed = true;
        self.last_press_was_paw_orb = false;
        self.last_paw_orb_click_at = None;
        self.hover_shrink_guard_rect = None;
        self.prev_open_panel_rect = None;
        self.panel_shrink_guard_age = 0.0;
        self.current_panel_size_pt = None;
        self.measured_tab_panel_h = None;
    }

    /// 仅清理指定页签的实测高度缓存，保留其他已访问页签高度以避免切回时二帧重测抖动。
    pub(super) fn invalidate_tab_measured_height(&mut self, tab: PawTab) {
        if self.measured_tab_panel_h.is_some_and(|(t, _, _)| t == tab) {
            self.measured_tab_panel_h = None;
        }
        self.measured_tab_panel_h_cache.retain(|(t, _), _| *t != tab);
    }

    /// 切页或切换子视图时保留已测算宽度并立即按目标页刷新高度提示，避免宽度回退或帧间跳跃。
    pub(super) fn refresh_panel_size_hint_for_active_page(&mut self) {
        let Some(prev) = self.current_panel_size_pt else {
            return;
        };
        let d_s = self
            .measured_panel_layout_key
            .map_or(1.0, |(_, scale_x100, _)| f32::from(scale_x100) / 100.0)
            .clamp(0.75, 1.08);
        let fallback_h = self.desired_panel_size_pt(1.0).y * d_s;
        let cached_h = if self.active_plugin_id.is_some() || self.reminders_page_open {
            None
        } else {
            self.measured_tab_panel_h_cache
                .iter()
                .filter(|((tab, _), _)| *tab == self.active_tab)
                .map(|(_, &h)| h * d_s)
                .fold(None, |acc: Option<f32>, h| Some(acc.map_or(h, |a| a.max(h))))
        };
        let est_h = cached_h
            .unwrap_or(fallback_h)
            .clamp(132.0 * d_s, (320.0 * d_s).min(346.0));
        self.current_panel_size_pt = Some(Vec2::new(prev.x, est_h));
    }

    /// 展开态切页或子视图切换前武装“高水位防误收”保护区，防止面板由高变矮把静止鼠标甩出面板而立刻自动收起。
    pub(super) fn arm_hover_shrink_guard(&mut self) {
        if let Some(cur) = self.top_last_panel_rect {
            self.hover_shrink_guard_rect = Some(match self.hover_shrink_guard_rect {
                Some(prev) => prev.union(cur),
                None => cur,
            });
            self.panel_shrink_guard_age = 0.0;
        }
    }

    const PAW_ORB_DOUBLE_CLICK_WINDOW: Duration = Duration::from_millis(500);

    pub(crate) fn note_paw_orb_press(&mut self, on_orb: bool) {
        self.last_press_was_paw_orb = on_orb;
        if !on_orb {
            self.last_paw_orb_click_at = None;
        }
    }

    pub(super) fn has_pending_paw_orb_double_click(&self) -> bool {
        self.last_paw_orb_click_at
            .is_some_and(|prev| prev.elapsed() <= Self::PAW_ORB_DOUBLE_CLICK_WINDOW)
    }

    pub(crate) fn register_paw_orb_click(&mut self) -> bool {
        let now = Instant::now();
        if let Some(prev) = self.last_paw_orb_click_at {
            if now.saturating_duration_since(prev) <= Self::PAW_ORB_DOUBLE_CLICK_WINDOW {
                self.last_paw_orb_click_at = None;
                self.hover_rearm_needed = true;
                self.top_hover_dwell = 0.0;
                return true;
            }
        }
        self.last_paw_orb_click_at = Some(now);
        false
    }

    pub(crate) fn consume_paw_orb_double_click(&mut self) -> bool {
        if !std::mem::take(&mut self.last_press_was_paw_orb) {
            self.last_paw_orb_click_at = None;
            return false;
        }
        self.register_paw_orb_click()
    }

    pub fn open_with_tab(&mut self, tab: Option<PawTab>, default_tab: PawTab) {
        if !self.open {
            self.open_generation = self.open_generation.wrapping_add(1);
        }
        self.open = true;
        self.active_plugin_id = None;
        self.reminders_page_open = false;
        self.opened_by_hover = false;
        self.pointer_entered_open_panel = false;
        self.top_hover_dwell = 0.0;
        self.lyrics_expanded = false;
        self.music_lyrics_open = false;
        self.show_context_menu = false;
        self.notice_popover_open = false;
        self.live_notice_key = None;
        self.live_notice_remaining = 0.0;
        self.pending_capsule_slot_tab = None;
        self.opened_from_strip = tab == Some(PawTab::Music);
        if let Some(explicit) = tab {
            self.active_tab = explicit;
            self.temp_unlisted_tab = Some(explicit);
        } else if !self.has_opened_once {
            self.active_tab = default_tab;
            self.temp_unlisted_tab = None;
        }
        self.has_opened_once = true;
        self.hover_shrink_guard_rect = None;
        self.prev_open_panel_rect = None;
        self.panel_shrink_guard_age = 0.0;
        self.measured_tab_panel_h = None;
        self.refresh_panel_size_hint_for_active_page();
    }

    pub fn remember_active_tab(&mut self, tab: PawTab) {
        self.active_tab = tab;
        self.has_opened_once = true;
    }

    pub fn open_plugin_panel(&mut self, plugin_id: String) {
        if !self.open {
            self.open_generation = self.open_generation.wrapping_add(1);
        }
        self.open = true;
        self.reminders_page_open = false;
        self.opened_by_hover = false;
        self.pointer_entered_open_panel = false;
        self.top_hover_dwell = 0.0;
        self.lyrics_expanded = false;
        self.music_lyrics_open = false;
        self.show_context_menu = false;
        self.notice_popover_open = false;
        self.live_notice_key = None;
        self.live_notice_remaining = 0.0;
        self.pending_capsule_slot_tab = None;
        self.opened_from_strip = false;
        self.temp_unlisted_tab = None;
        self.active_plugin_id = Some(plugin_id);
        self.hover_shrink_guard_rect = None;
        self.prev_open_panel_rect = None;
        self.panel_shrink_guard_age = 0.0;
        self.measured_tab_panel_h = None;
        self.refresh_panel_size_hint_for_active_page();
    }

    pub fn set_plugin_panels(
        &mut self,
        panels: Vec<pawkit_core::PluginPanelSnapshot>,
        capsules: Vec<(String, pawkit_core::CapsuleSummary)>,
    ) {
        if let Some(ref active_id) = self.active_plugin_id {
            if !panels.iter().any(|p| p.plugin_id == *active_id) {
                self.active_plugin_id = None;
                self.measured_tab_panel_h = None;
                self.refresh_panel_size_hint_for_active_page();
            }
        }
        self.plugin_panels = panels;
        self.plugin_capsules = capsules;
    }

    pub fn plugin_panels(&self) -> &[pawkit_core::PluginPanelSnapshot] {
        &self.plugin_panels
    }

    pub fn plugin_capsules(&self) -> &[(String, pawkit_core::CapsuleSummary)] {
        &self.plugin_capsules
    }

    pub fn toggle(&mut self, default_tab: PawTab) {
        if self.open {
            self.close();
        } else {
            let slot_tab = self.pending_capsule_slot_tab.take();
            self.open_with_tab(slot_tab, default_tab);
        }
    }

    pub(crate) fn set_reminders_page(&mut self, open: bool) {
        // 待处理提醒已直接并排展示在收起态胶囊上，不再切换到单独的「待处理提醒」面板页。
        self.reminders_page_open = false;
        if open {
            self.active_plugin_id = None;
        }
        self.measured_tab_panel_h = None;
        self.refresh_panel_size_hint_for_active_page();
    }

    pub fn set_top_avoid_overlap(&mut self, overlap: bool) {
        self.top_avoid_overlap = overlap;
    }

    #[cfg(any(windows, test))]
    #[allow(dead_code)]
    pub(crate) fn top_avoidance_screen_rect(
        &self,
        placement: TopFixedPlacement,
        stage_scale: f32,
    ) -> (i32, i32, i32, i32) {
        self.top_avoidance_screen_rect_with_shape(placement, stage_scale, false)
    }

    #[cfg(any(windows, test))]
    pub(crate) fn top_avoidance_screen_rect_with_shape(
        &self,
        placement: TopFixedPlacement,
        stage_scale: f32,
        is_notch: bool,
    ) -> (i32, i32, i32, i32) {
        // Retain the regular capsule footprint while minimized to avoid toggling on its new rectangle.
        let scale = stage_ui_scale(stage_scale).min(1.06);
        let height = (30.0 * scale).clamp(28.0, 33.0);
        let reference_width = if self.capsule_anim_w > 1.0 {
            self.capsule_anim_w
        } else {
            (103.0 * scale).clamp(96.0, 112.0)
        };
        let edge_margin = if is_notch {
            crate::ui::notch_shape::NOTCH_COLLAPSED_FLARE + 6.0
        } else {
            3.0
        };
        let width = reference_width.clamp(height, (placement.win_w_pt - edge_margin * 2.0).max(height));
        let min_center = width * 0.5 + edge_margin;
        let center = placement.paw_center_x_in_win.clamp(
            min_center,
            (placement.win_w_pt - min_center).max(min_center),
        );
        let top_pad = if is_notch { 0.0 } else { 3.0 };
        let ppp = placement.monitor_ppp;
        (
            placement.win_x_px + ((center - width * 0.5) * ppp).floor() as i32,
            placement.win_y_px + (top_pad * ppp).floor() as i32,
            placement.win_x_px + ((center + width * 0.5) * ppp).ceil() as i32,
            placement.win_y_px + ((top_pad + height) * ppp).ceil() as i32,
        )
    }

    pub fn is_top_avoid_slim(&self) -> bool {
        self.top_avoid_slim_t > 0.45
    }

    pub fn set_sedentary_stand_feedback(&mut self, recorded: bool) {
        self.sedentary_stand_recorded = recorded;
    }

    pub fn is_music_lyrics_expanded(&self) -> bool {
        self.lyrics_expanded || self.music_lyrics_open
    }

    pub(super) fn set_music_lyrics_expanded(&mut self, expanded: bool) {
        self.lyrics_expanded = expanded;
        self.music_lyrics_open = expanded;
        self.invalidate_tab_measured_height(PawTab::Music);
        self.refresh_panel_size_hint_for_active_page();
    }

    pub fn set_ai_quota_snapshot(
        &mut self,
        snapshot: crate::assist::ai_quota::AiQuotaStateSnapshot,
    ) {
        self.ai_quota_snapshot = Some(snapshot);
    }

    pub fn set_ai_sessions_snapshot(
        &mut self,
        snap: Option<std::sync::Arc<crate::assist::ai_sessions::AgentSessionSnapshot>>,
    ) {
        self.ai_sessions_snapshot = snap;
        self.prune_ai_session_completed_acks();
    }

    pub fn set_ai_session_jump_feedback(&mut self, thread_id: String, message: String) {
        self.ai_session_jump_feedback = Some((thread_id, message, Instant::now()));
    }

    pub(crate) fn acknowledge_completed_ai_sessions(&mut self) {
        let Some(snap) = self.ai_sessions_snapshot.as_ref() else {
            return;
        };
        let filter = self.ai_session_provider_filter;
        for session in &snap.sessions {
            if session.phase == crate::assist::ai_sessions::SessionPhase::Completed
                && filter.is_none_or(|p| session.key.provider == p)
            {
                let id = session.key.canonical_id();
                self.ai_session_completed_acked
                    .entry(id)
                    .and_modify(|ts| *ts = (*ts).max(session.updated_at_ts))
                    .or_insert(session.updated_at_ts);
            }
        }
    }

    pub(crate) fn prune_ai_session_completed_acks(&mut self) {
        let Some(snap) = self.ai_sessions_snapshot.as_ref() else {
            self.ai_session_completed_acked.clear();
            return;
        };
        self.ai_session_completed_acked
            .retain(|id, _| snap.sessions.iter().any(|s| s.key.canonical_id() == *id));
    }

    #[cfg(test)]
    pub(crate) fn is_ai_session_completed_acked(&self, canonical_id: &str, updated_ts: i64) -> bool {
        self.ai_session_completed_acked
            .get(canonical_id)
            .is_some_and(|&seen_ts| seen_ts >= updated_ts)
    }

    pub fn open_ai_sessions_tab_for(
        &mut self,
        provider: Option<crate::assist::ai_sessions::AgentProvider>,
    ) {
        self.ai_subtab = AiSubTab::Sessions;
        self.ai_subtab_user_chosen = true;
        self.ai_session_provider_filter = provider;
        self.acknowledge_completed_ai_sessions();
        self.open_with_tab(Some(PawTab::AiQuota), PawTab::AiQuota);
    }

    pub fn open_ai_sessions_tab(&mut self) {
        self.open_ai_sessions_tab_for(None);
    }

    pub fn open_ai_quota_tab(&mut self) {
        self.ai_subtab = AiSubTab::Quota;
        self.ai_subtab_user_chosen = true;
        self.open_with_tab(Some(PawTab::AiQuota), PawTab::AiQuota);
    }

    pub(crate) fn prune_ai_low_quota_acks(&mut self, settings: &Settings) {
        if !settings.ai_quota.enabled || !settings.ai_quota.low_quota_remind {
            self.ai_low_quota_acked.clear();
            return;
        }
        self.ai_low_quota_acked.retain(|id, _| {
            settings
                .ai_quota
                .accounts
                .iter()
                .any(|a| a.enabled && a.id == *id)
        });
        let Some(quota_state) = self.ai_quota_snapshot.as_ref() else {
            return;
        };
        let thresh = settings.ai_quota.low_quota_threshold_pct as f32;
        let mut to_remove = Vec::new();
        for acc in settings.ai_quota.enabled_accounts() {
            let Some(acc_snap) = quota_state
                .statuses
                .get(&acc.id)
                .and_then(|st| st.snapshot())
            else {
                continue;
            };
            let sel_lbl = self.effective_ai_selected_window(acc);
            let Some(rem_pct) = acc_snap
                .selected_remaining_pct(acc.target_balance, sel_lbl)
                .map(|p| p.clamp(0.0, 100.0))
            else {
                continue;
            };
            if rem_pct >= thresh + 5.0 {
                to_remove.push(acc.id.clone());
            } else if rem_pct <= thresh {
                let cur_reset_ts = ai_account_selected_reset_ts(acc_snap, sel_lbl);
                if self.ai_low_quota_acked.contains_key(&acc.id)
                    && !self.is_ai_low_quota_acked(&acc.id, cur_reset_ts)
                {
                    to_remove.push(acc.id.clone());
                }
            }
        }
        for id in to_remove {
            self.ai_low_quota_acked.remove(&id);
        }
    }

    pub(super) fn effective_ai_selected_window<'a>(
        &'a self,
        acc: &'a crate::assist::ai_quota::AiAccount,
    ) -> Option<&'a str> {
        self.ai_selected_window_by_account
            .get(&acc.id)
            .map(String::as_str)
            .filter(|s| !s.trim().is_empty())
            .or_else(|| {
                let persisted = acc.selected_window_label.trim();
                (!persisted.is_empty()).then_some(persisted)
            })
    }

    pub(crate) fn acknowledge_active_ai_low_quota(&mut self, settings: &Settings) {
        if !settings.ai_quota.enabled || !settings.ai_quota.low_quota_remind {
            return;
        }
        let enabled = settings.ai_quota.enabled_accounts();
        let Some(acc) = enabled
            .iter()
            .copied()
            .find(|a| a.id == settings.ai_quota.selected_account_id)
            .or_else(|| enabled.first().copied())
        else {
            return;
        };
        let Some(acc_snap) = self
            .ai_quota_snapshot
            .as_ref()
            .and_then(|q| q.statuses.get(&acc.id))
            .and_then(|st| st.snapshot())
        else {
            return;
        };
        let sel_lbl = self.effective_ai_selected_window(acc);
        let Some(rem_pct) = acc_snap
            .selected_remaining_pct(acc.target_balance, sel_lbl)
            .map(|p| p.clamp(0.0, 100.0))
        else {
            return;
        };
        if rem_pct <= settings.ai_quota.low_quota_threshold_pct as f32 {
            self.ai_low_quota_acked
                .insert(acc.id.clone(), ai_account_selected_reset_ts(acc_snap, sel_lbl));
        }
    }

    pub(crate) fn is_ai_low_quota_acked(
        &self,
        account_id: &str,
        current_reset_ts: Option<i64>,
    ) -> bool {
        is_ai_low_quota_acked_in_map(&self.ai_low_quota_acked, account_id, current_reset_ts)
    }

    pub fn set_stock_snapshot(
        &mut self,
        snapshot: std::sync::Arc<crate::assist::stock_watch::StockStateSnapshot>,
    ) {
        self.stock_snapshot = Some(snapshot);
    }

    pub fn open_stock_detail(&mut self, id: crate::assist::stock_watch::SecurityId) {
        self.open_with_tab(Some(PawTab::Stock), PawTab::Stock);
        self.stock_state.subview = stock_tab::StockSubview::Detail(id.clone());
        self.stock_state.reset_ephemeral();
        self.stock_state.pending_kline_request = Some(id);
    }

    pub(crate) fn stays_open_on_dismiss(&self) -> bool {
        self.open && self.pinned_open
    }

    pub fn close(&mut self) {
        self.open = false;
        self.pinned_open = false;
        self.active_plugin_id = None;
        self.opened_by_hover = false;
        self.pointer_entered_open_panel = false;
        self.top_hover_dwell = 0.0;
        self.hover_rearm_needed = true;
        self.lyrics_expanded = false;
        self.music_lyrics_open = false;
        self.opened_from_strip = false;
        self.temp_unlisted_tab = None;
        self.pending_capsule_slot_tab = None;
        self.reminders_page_open = false;
        self.notice_popover_open = false;
        self.clipboard_tab.reset_interaction();
        self.shelf_tab.close_menu();
        self.stock_state.reset_ephemeral();
        self.revealed_otp_key = None;
        self.wireless_focus_id = None;
        self.ai_session_provider_filter = None;
        self.weather_solar_open = false;
        self.weather_solar_opened_at = 0.0;
        self.calendar_composer_open = false;
        self.reset_todo_composer(TodoComposer::Closed);
        self.hover_shrink_guard_rect = None;
        self.prev_open_panel_rect = None;
        self.panel_shrink_guard_age = 0.0;
        self.current_panel_size_pt = None;
        self.measured_tab_panel_h = None;
    }

    pub fn close_for_drag(&mut self) {
        self.close();
        self.last_press_was_paw_orb = false;
        self.last_paw_orb_click_at = None;
        self.panel_t = 0.0;
        self.panel_vel = 0.0;
    }

    pub fn is_animating(&self) -> bool {
        (self.open && ((self.panel_t - 1.0).abs() > 0.005 || self.panel_vel.abs() > 0.02))
            || (!self.open && (self.panel_t > 0.005 || self.panel_vel.abs() > 0.02))
            || (self.hover_t > 0.01 && self.hover_t < 0.99)
            || self.bell_swing_elapsed < 2.2
    }

    /// 指针是否正位于猫爪、音乐简栏、提醒浮卡或展开面板交互热区上（用于即刻屏蔽猫身抚摸光标）。
    pub fn contains_pointer(&self, pos: Option<Pos2>) -> bool {
        let Some(p) = pos else {
            return false;
        };
        self.last_paw_rect.is_some_and(|r| r.expand(4.0).contains(p))
            || self.last_bar_rect.is_some_and(|r| r.expand(4.0).contains(p))
            || (self.notice_popover_open
                && self.last_popover_rect.is_some_and(|r| r.expand(6.0).contains(p)))
            || (self.open && self.last_panel_rect.is_some_and(|r| r.expand(6.0).contains(p)))
    }

    pub(crate) fn beside_paw_center(&self) -> Option<Pos2> {
        self.last_paw_rect.map(|rect| rect.center())
    }

    /// 返回当前展开面板的窗口逻辑矩形（仅在面板展开且已布局后返回）。
    pub fn panel_rect(&self) -> Option<Rect> {
        if self.open {
            self.last_panel_rect
        } else {
            None
        }
    }

    /// 每帧渲染前根据最新可见性与播放状态清理失效的上一帧热区缓存。
    pub fn prepare_frame(&mut self, settings: &Settings, media_playing: bool) {
        if settings.paw_visibility == PawVisibility::Hidden
            || settings.paw_anchor_mode != PawAnchorMode::BesideCat
        {
            self.last_paw_rect = None;
            self.beside_paw = None;
            self.last_bar_rect = None;
            self.last_popover_rect = None;
            self.paw_alpha = 0.0;
            if settings.paw_anchor_mode != PawAnchorMode::BesideCat {
                self.last_panel_rect = None;
            }
        }
        if !should_show_music_strip(settings, media_playing, self.open)
            || settings.paw_anchor_mode != PawAnchorMode::BesideCat
        {
            self.last_bar_rect = None;
        }
        if !self.open {
            self.last_panel_rect = None;
        }
        if !self.notice_popover_open {
            self.last_popover_rect = None;
        }
    }

    pub fn clear_hover_state(&mut self) {
        self.hover_grace = 0.0;
        self.hover_t = 0.0;
        self.last_bar_rect = None;
    }

    fn ensure_cover_texture(
        &mut self,
        ctx: &egui::Context,
        media: Option<&MediaSnapshot>,
    ) -> Option<TextureHandle> {
        let m = media?;
        let thumb = m.thumbnail.as_ref()?;
        if thumb.width == 0
            || thumb.height == 0
            || thumb.rgba.len() < (thumb.width * thumb.height * 4) as usize
        {
            return None;
        }
        let key = m.track_key();
        if let Some((cached_key, tex)) = &self.cover_cache {
            if cached_key == &key {
                return Some(tex.clone());
            }
        }
        let img = ColorImage::from_rgba_unmultiplied(
            [thumb.width as usize, thumb.height as usize],
            &thumb.rgba,
        );
        let tex = ctx.load_texture(format!("peeko_paw_cover_{key}"), img, TextureOptions::LINEAR);
        self.cover_cache = Some((key, tex.clone()));
        Some(tex)
    }
}

/// 判断是否应显示猫爪旁精简音乐栏（无音乐时严格隐藏）。
pub fn should_show_music_strip(
    settings: &Settings,
    media_playing: bool,
    panel_open: bool,
) -> bool {
    media_playing && !panel_open && settings.paw_music_bar_mode != PawMusicBarMode::Hidden
}

#[inline]
fn step_anim(cur: &mut f32, target: f32, dt: f32, speed: f32, reduce_motion: bool) -> bool {
    if reduce_motion {
        let changed = (*cur - target).abs() > 1e-4;
        *cur = target;
        return changed;
    }
    let next = *cur + (target - *cur) * (1.0 - (-dt * speed).exp());
    if (target - next).abs() < 0.01 {
        let changed = (*cur - target).abs() > 1e-4;
        *cur = target;
        changed
    } else {
        *cur = next;
        true
    }
}

/// 展开偏柔和落地、收起快速离场的非对称面板动画步进（入场阻尼平缓、退场干脆利落）。
#[cfg(test)]
#[inline]
fn step_panel_anim(cur: &mut f32, open: bool, dt: f32, reduce_motion: bool) -> bool {
    let target = if open { 1.0 } else { 0.0 };
    let speed = if open { 18.0 } else { 24.0 };
    step_anim(cur, target, dt, speed, reduce_motion)
}

fn top_capsule_hover_bridge_rect(
    stage_min_y: f32,
    paw_rect: Rect,
    show_collapsed_capsule: bool,
    morph_t: f32,
) -> Option<Rect> {
    if show_collapsed_capsule && morph_t > 0.14 && (paw_rect.min.y - stage_min_y) <= 10.0 {
        Some(Rect::from_min_max(
            Pos2::new(paw_rect.min.x, stage_min_y),
            paw_rect.max,
        ))
    } else {
        None
    }
}

fn format_file_size_short(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.0} KB", bytes as f64 / 1024.0)
    } else if bytes < 1024 * 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    } else {
        format!("{:.2} GB", bytes as f64 / (1024.0 * 1024.0 * 1024.0))
    }
}

struct PawPanelBodyData<'a> {
    now: DateTime<Local>,
    settings: &'a Settings,
    daily: &'a mut DailyState,
    pomo: Pomodoro,
    sedentary_secs: f64,
    weather: &'a WeatherPairSnapshot,
    clip_svc: &'a SafeClipboardService,
    recent_otps: &'a [OtpDelivery],
    media: Option<&'a MediaSnapshot>,
    lyrics: Option<&'a LyricsSnapshot>,
    calendar: Option<&'a CalendarSnapshot>,
    bag: &'a PawBagSummary,
    unreads_count: usize,
}

pub(super) fn resolve_fluid_cloud_tint(
    ctx: &egui::Context,
    media: Option<&MediaSnapshot>,
    allow_paused: bool,
) -> [f32; 3] {
    if let Some(m) = media.filter(|m| m.playing || allow_paused) {
        let track_key = m.track_key();
        let cache_id = Id::new("peeko_fluid_tint_cache");
        if let Some((cached_key, rgb)) =
            ctx.data(|d| d.get_temp::<(String, [f32; 3])>(cache_id))
        {
            if cached_key == track_key {
                return rgb;
            }
        }
        let rgb = if let Some(th) = &m.thumbnail {
            crate::ui::island_paint::FluidCloud::tint_from_rgba(th.width, th.height, &th.rgba)
        } else {
            crate::ui::island_paint::FluidCloud::tint_from_title(&m.title)
        };
        ctx.data_mut(|d| d.insert_temp(cache_id, (track_key, rgb)));
        rgb
    } else {
        crate::ui::island_paint::FLUID_NEUTRAL_RGB
    }
}

fn split_row(
    ui: &mut egui::Ui,
    height: f32,
    left: impl FnOnce(&mut egui::Ui),
    right: impl FnOnce(&mut egui::Ui),
) {
    crate::ui::theme::controls::split_row_layout(ui, height, 24.0, 12.0, true, left, right);
}

pub(super) fn small_circle_btn(
    ui: &mut egui::Ui,
    symbol: &str,
    s: f32,
    _tip: &str,
) -> egui::Response {
    // 顶栏纯几何矢量图标钮（齿轮 / 关闭）：锐利对称、悬停柔底、按压微缩
    let skin = active_desktop_skin(ui.ctx());
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(20.0 * s), Sense::click());
    if ui.is_rect_visible(rect) {
        let hovered = resp.hovered();
        let pressed = resp.is_pointer_button_down_on();
        let k = if pressed { 0.90 } else { 1.0 };
        let c = rect.center();
        if hovered {
            let bg = if symbol == "×" && !skin.is_dark {
                skin.coral_soft
            } else {
                skin.hover_fill
            };
            ui.painter().circle_filled(c, 9.5 * s * k, bg);
        }
        let fg = if hovered && symbol == "×" {
            skin.workbench_accent(skin.coral)
        } else if hovered {
            skin.text_primary
        } else {
            skin.text_secondary
        };
        let p = ui.painter();
        let sk = s * k;
        if symbol == "×" {
            let d = 3.2 * sk;
            let st = Stroke::new(1.4 * sk, fg);
            p.line_segment([c - Vec2::splat(d), c + Vec2::splat(d)], st);
            p.line_segment([Pos2::new(c.x - d, c.y + d), Pos2::new(c.x + d, c.y - d)], st);
        } else if symbol == "⚙" {
            workbench::paint_header_gear_icon(p, c, 12.4 * sk, fg);
        }
        let g = p.layout_no_wrap(
            symbol.to_string(),
            tfont(Surface::Panel, TypeRole::Caption, s),
            if symbol == "×" || symbol == "⚙" {
                Color32::TRANSPARENT
            } else {
                fg
            },
        );
        paint_crisp_galley(
            p,
            c - g.mesh_bounds.center().to_vec2(),
            g,
            if symbol == "×" || symbol == "⚙" {
                Color32::TRANSPARENT
            } else {
                fg
            },
        );
    }
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

fn format_mmss(secs: f64) -> String {
    let total = secs.max(0.0).floor() as u32;
    format!("{:02}:{:02}", total / 60, total % 60)
}

/// 将系统 SMTC `SourceAppUserModelId` 或播放器进程名转换为清爽友好的中文/品牌显示名称。
pub fn friendly_media_source(source: &str) -> String {
    let trimmed = source.trim();
    let low = trimmed.to_ascii_lowercase();
    if low.contains("cloudmusic") || low.contains("netease") {
        "网易云音乐".into()
    } else if low.contains("qqmusic") {
        "QQ 音乐".into()
    } else if low.contains("kugou") {
        "酷狗音乐".into()
    } else if low.contains("kwmusic") || low.contains("kuwo") {
        "酷我音乐".into()
    } else if low.contains("sodamusic") || trimmed.contains("汽水") {
        "汽水音乐".into()
    } else if low.contains("bodian") {
        "波点音乐".into()
    } else if low.contains("spotify") {
        "Spotify".into()
    } else if low.contains("apple") || low.contains("itunes") {
        "Apple Music".into()
    } else if low.contains("yesplaymusic") {
        "YesPlayMusic".into()
    } else if low.contains("lx-music") || low.contains("lxmusic") {
        "洛雪音乐".into()
    } else if low.contains("foobar2000") {
        "Foobar2000".into()
    } else if low.contains("musicbee") {
        "MusicBee".into()
    } else if low.contains("aimp") {
        "AIMP".into()
    } else if low.contains("msedge") {
        "Edge".into()
    } else if low.contains("chrome") {
        "Chrome".into()
    } else if low.contains("firefox") {
        "Firefox".into()
    } else if low.contains("brave") {
        "Brave".into()
    } else if trimmed.is_empty() {
        "系统媒体".into()
    } else {
        let base = trimmed.rsplit(['\\', '/', '!']).next().unwrap_or(trimmed);
        let stem = base
            .strip_suffix(".exe")
            .or_else(|| base.strip_suffix(".EXE"))
            .unwrap_or(base);
        preview_single_line(stem, 14)
    }
}

/// 精雕几何水滴矢量图标（尖顶切线接圆腹 + 左上晶莹反光点，在小尺寸胶囊内依然一眼可辨）。
pub(super) fn paint_droplet_glyph(painter: &egui::Painter, center: Pos2, size: f32, color: Color32) {
    let r = size * 0.36;
    let belly = Pos2::new(center.x, center.y + size * 0.5 - r);
    let tip = Pos2::new(center.x, center.y - size * 0.48);
    let d = (belly.y - tip.y).max(0.5);
    let phi = (r / d).clamp(-0.98, 0.98).acos();
    let mut pts = Vec::with_capacity(20);
    pts.push(tip);
    let n = 16usize;
    for i in 0..=n {
        let b = phi + (std::f32::consts::TAU - 2.0 * phi) * (i as f32 / n as f32);
        pts.push(Pos2::new(belly.x + r * b.sin(), belly.y - r * b.cos()));
    }
    painter.add(egui::Shape::convex_polygon(pts, color, Stroke::NONE));
    painter.circle_filled(
        belly + Vec2::new(-r * 0.34, -r * 0.22),
        (r * 0.24).max(0.75),
        Color32::from_rgba_unmultiplied(255, 255, 255, 195),
    );
}

/// 精雕双连八分音符矢量图标（饱满双符头 + 双符干 + 斜横梁，音乐语义一目了然）。
pub(super) fn paint_beamed_note_glyph(painter: &egui::Painter, center: Pos2, size: f32, color: Color32) {
    let u = size;
    let h1 = center + Vec2::new(-u * 0.24, u * 0.26);
    let h2 = center + Vec2::new(u * 0.22, u * 0.16);
    painter.circle_filled(h1, u * 0.16, color);
    painter.circle_filled(h2, u * 0.16, color);
    let s1_x = h1.x + u * 0.11;
    let s2_x = h2.x + u * 0.11;
    let top1_y = center.y - u * 0.28;
    let top2_y = center.y - u * 0.40;
    let stem_w = (u * 0.13).max(1.25);
    painter.line_segment(
        [Pos2::new(s1_x, h1.y), Pos2::new(s1_x, top1_y)],
        Stroke::new(stem_w, color),
    );
    painter.line_segment(
        [Pos2::new(s2_x, h2.y), Pos2::new(s2_x, top2_y)],
        Stroke::new(stem_w, color),
    );
    let beam_h = (u * 0.15).max(1.4);
    painter.add(egui::Shape::convex_polygon(
        vec![
            Pos2::new(s1_x - stem_w * 0.45, top1_y),
            Pos2::new(s2_x + stem_w * 0.45, top2_y),
            Pos2::new(s2_x + stem_w * 0.45, top2_y + beam_h),
            Pos2::new(s1_x - stem_w * 0.45, top1_y + beam_h),
        ],
        color,
        Stroke::NONE,
    ));
}

/// 精雕对勾矢量图标。
pub(super) fn paint_check_glyph(painter: &egui::Painter, center: Pos2, radius: f32, color: Color32) {
    let a = center + Vec2::new(-radius * 0.88, radius * 0.04);
    let b = center + Vec2::new(-radius * 0.20, radius * 0.72);
    let d = center + Vec2::new(radius * 0.96, -radius * 0.68);
    painter.add(egui::Shape::line(
        vec![a, b, d],
        Stroke::new((radius * 0.48).max(1.5), color),
    ));
}

/// 精雕番茄秒表矢量图标。
pub(super) fn paint_stopwatch_glyph(painter: &egui::Painter, center: Pos2, size: f32, color: Color32) {
    let r = size * 0.42;
    let c = center + Vec2::new(0.0, size * 0.06);
    painter.circle_stroke(c, r, Stroke::new((size * 0.15).max(1.3), color));
    painter.line_segment(
        [
            Pos2::new(c.x - size * 0.18, c.y - r - size * 0.15),
            Pos2::new(c.x + size * 0.18, c.y - r - size * 0.15),
        ],
        Stroke::new((size * 0.14).max(1.2), color),
    );
    painter.line_segment(
        [c, c + Vec2::new(0.0, -r * 0.58)],
        Stroke::new((size * 0.14).max(1.2), color),
    );
    painter.line_segment(
        [c, c + Vec2::new(r * 0.48, r * 0.22)],
        Stroke::new((size * 0.14).max(1.2), color),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn top_avoidance_uses_the_regular_capsule_on_the_selected_screen() {
        use crate::shell::env_sense::rect_overlaps_top_zone;
        use crate::shell::native_stage::{resolve_top_paw_canvas, MonitorWorkArea};

        let placement = resolve_top_paw_canvas(0.5, Some(1), &[
            MonitorWorkArea { index: 0, work_area: (0, 0, 1920, 1040), scale_factor_x100: 100, primary: true },
            MonitorWorkArea { index: 1, work_area: (-1920, -120, 0, 900), scale_factor_x100: 150, primary: false },
        ]);
        let mut state = PawPanelState::default();
        let compact = state.top_avoidance_screen_rect(placement, 1.0);
        state.capsule_anim_w = 340.0;
        let music = state.top_avoidance_screen_rect(placement, 1.0);
        assert!(music.0 < compact.0 && music.2 > compact.2 && music.2 < 0);
        assert!(rect_overlaps_top_zone((music.0, music.1, compact.0, music.3 + 40), music));
        assert!(!rect_overlaps_top_zone((0, -120, 1920, 925), music));
        assert!(!rect_overlaps_top_zone((music.0, music.3, music.2, music.3 + 40), music));
        state.top_avoid_slim_t = 1.0;
        assert_eq!(state.top_avoidance_screen_rect(placement, 1.0), music);
    }

    #[test]
    fn top_capsule_bridge_only_applies_near_top_edge_when_morphed() {
        let cap = Rect::from_min_size(Pos2::new(40.0, 3.0), Vec2::new(236.0, 34.0));
        let bridge = top_capsule_hover_bridge_rect(0.0, cap, true, 1.0).expect("near top should bridge");
        assert_eq!(bridge.min.y, 0.0);
        assert_eq!(bridge.max.y, cap.max.y);
        assert_eq!(bridge.min.x, cap.min.x);

        let low = Rect::from_min_size(Pos2::new(40.0, 18.0), Vec2::new(236.0, 34.0));
        assert!(top_capsule_hover_bridge_rect(0.0, low, true, 1.0).is_none());
        assert!(top_capsule_hover_bridge_rect(0.0, cap, false, 1.0).is_none());
        assert!(top_capsule_hover_bridge_rect(0.0, cap, true, 0.05).is_none());
    }

    #[test]
    fn health_quick_card_shows_one_action_and_leaves_other_reminders_in_the_inbox() {
        fn find_label(shape: &egui::Shape, label: &str) -> Option<Pos2> {
            match shape {
                egui::Shape::Text(text) if text.galley.text() == label => {
                    Some(text.pos + text.galley.size() * 0.5)
                }
                egui::Shape::Vec(shapes) => shapes.iter().find_map(|shape| find_label(shape, label)),
                _ => None,
            }
        }

        let items = [
            (PawBagIcon::Water, "water", "饮水提醒", "喝一杯", PawBagAction::DrinkWater),
            (PawBagIcon::Sedentary, "sit", "久坐提醒", "起身了", PawBagAction::DoStretch),
        ];
        let bag = PawBagSummary {
            icon: PawBagIcon::Water,
            has_more_dot: true,
            hover_tooltip: String::new(),
            items: items.into_iter().map(|(icon, key, title, action_label, action)| {
                PawBagPendingItem {
                    key: key.to_owned(),
                    icon,
                    title: title.to_owned(),
                    summary: String::new(),
                    action_label: action_label.to_owned(),
                    action,
                    reminder_id: Some(key.to_owned()),
                    can_snooze_bubble: false,
                }
            }).collect(),
        };
        let bounds = Rect::from_min_size(Pos2::ZERO, Vec2::new(342.0, 228.0));
        let capsule = Rect::from_center_size(Pos2::new(171.0, 22.0), Vec2::new(170.0, 38.0));
        let ctx = egui::Context::default();
        crate::ui::theme::install_fonts_and_theme(&ctx);
        let mut state = PawPanelState::default();
        state.reminders_managed = true;
        let frame = |state: &mut PawPanelState, bag: &PawBagSummary, events| {
            let mut out = PawFrameOutput::default();
            let shapes = ctx.run(
                egui::RawInput { screen_rect: Some(bounds), events, ..Default::default() },
                |ctx| {
                    let card = state.render_collapsed_notice_popover(
                        ctx, bounds, capsule, bag, PawTab::Music, 1.0, &mut false, &mut out,
                    ).expect("reminder card fits inside the viewport");
                    assert!(bounds.contains_rect(card));
                    assert!((2.0..=6.0).contains(&(card.top() - capsule.bottom())),
                        "the reminder card should sit immediately below the entry: {card:?}");
                },
            ).shapes;
            (shapes, out.commands)
        };
        let click = |state: &mut PawPanelState, pos| {
            let mut commands = Vec::new();
            for pressed in [true, false] {
                let (_, actions) = frame(state, &bag, vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ]);
                commands.extend(actions);
            }
            commands
        };
        let label_in = |shapes: &[egui::epaint::ClippedShape], label: &str| {
            shapes.iter().find_map(|shape| {
                find_label(&shape.shape, label).filter(|pos| shape.clip_rect.contains(*pos))
            })
        };

        state.toggle_notice_popover(Some("water"));
        let _ = frame(&mut state, &bag, vec![]);
        let (shapes, _) = frame(&mut state, &bag, vec![]);
        assert!(label_in(&shapes, "待处理提醒 (2)").is_none());
        assert!(label_in(&shapes, "起身了").is_none());
        let pos = label_in(&shapes, "喝一杯").expect("quick check-in button visible");
        let commands = click(&mut state, pos);
        assert!(matches!(commands.as_slice(),
            [StageCommand::ResolveReminder { key, action }]
                if key == "water" && matches!(action.as_ref(), StageCommand::DrinkWater)));
        assert!(!state.notice_popover_open);

        state.toggle_notice_popover(Some("sit"));
        let _ = frame(&mut state, &bag, vec![]);
        let (shapes, _) = frame(&mut state, &bag, vec![]);
        assert!(label_in(&shapes, "喝一杯").is_none());
        let pos = label_in(&shapes, "稍后").expect("quick snooze button visible");
        let commands = click(&mut state, pos);
        assert!(matches!(commands.as_slice(),
            [StageCommand::SnoozeReminder { id, .. }] if id == "sit"));
        assert!(!state.notice_popover_open);

        state.toggle_notice_popover(None);
        let mut out_none = PawFrameOutput::default();
        let _ = ctx.run(
            egui::RawInput { screen_rect: Some(bounds), ..Default::default() },
            |ctx| {
                let card = state.render_collapsed_notice_popover(
                    ctx, bounds, capsule, &bag, PawTab::Music, 1.0, &mut false, &mut out_none,
                );
                assert!(
                    card.is_none(),
                    "多条「待处理提醒」下拉清单已移除，未指定单条时不得再弹出浮卡"
                );
            },
        );
        assert!(!state.notice_popover_open);

        let mut remaining = bag.clone();
        remaining.items.remove(0);
        let event = |pressed| vec![
            egui::Event::PointerMoved(pos),
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            },
        ];
        state.toggle_notice_popover(Some("water"));
        frame(&mut state, &bag, vec![]);
        let (_, down) = frame(&mut state, &bag, event(true));
        assert!(down.is_empty());
        let mut out_up = PawFrameOutput::default();
        let _ = ctx.run(
            egui::RawInput { screen_rect: Some(bounds), events: event(false), ..Default::default() },
            |ctx| {
                let _ = state.render_collapsed_notice_popover(
                    ctx, bounds, capsule, &remaining, PawTab::Music, 1.0, &mut false, &mut out_up,
                );
            },
        );
        assert!(out_up.commands.is_empty(), "按下一条提醒后，松手不能触发补位的下一条");
    }

    #[test]
    fn same_process_messenger_windows_keep_distinct_row_ids() {
        let unreads = [
            UnreadItem { client: MessengerClient::Qq, pid: 200, window: 400 },
            UnreadItem { client: MessengerClient::Qq, pid: 200, window: 401 },
        ];
        let bag = resolve_paw_bag_summary_with_reminders(
            &Settings::default(), &[], Local::now(), 0.0, &[], None, &unreads, None, false, true,
        );
        assert_eq!(bag.items.len(), 1, "同一通讯软件多个未读窗口应合并为 1 个图标");
        assert_eq!(bag.items[0].icon, PawBagIcon::Qq);
        assert_eq!(bag.items[0].summary, "QQ · 2 个窗口");
        assert!(matches!(
            bag.items[0].action,
            PawBagAction::OpenMessenger(Some(target)) if target == unreads[1]
        ));

        // 未识别 toast (pid == 0) 在后时仍优先保留已识别目标且不分裂为两个 QQ 图标
        let mixed = [
            UnreadItem { client: MessengerClient::Qq, pid: 200, window: 400 },
            UnreadItem::unidentified(MessengerClient::Qq),
        ];
        let mixed_bag = resolve_paw_bag_summary_with_reminders(
            &Settings::default(), &[], Local::now(), 0.0, &[], None, &mixed, None, false, true,
        );
        assert_eq!(mixed_bag.items.len(), 1);
        assert!(matches!(
            mixed_bag.items[0].action,
            PawBagAction::OpenMessenger(Some(target)) if target == mixed[0]
        ));
    }

    #[test]
    fn add_pending_notices_dedups_messenger_alert_against_passive_unread_and_arms_live_banner() {
        use crate::care::notify_queue::NotifyCategory;

        let ctx = egui::Context::default();
        let now = Local::now();
        let settings = Settings::default();
        let qq_unread = UnreadItem { client: MessengerClient::Qq, pid: 512, window: 900 };
        let mut state = PawPanelState::default();
        state.reminders_managed = true;
        state.bag_is_presenting = true;
        state.reminder_dispatch_key = Some("messenger-alert-Qq-512".to_owned());

        let bubble = SpeechBubble {
            title: "QQ有新消息".to_owned(),
            body: String::new(),
            action_label: Some("查看".to_owned()),
            action: Some(BubbleAction::OpenMessenger(Some(qq_unread))),
            remaining_secs: 5.5,
            is_messenger_alert: true,
        };
        state.sync_active_bubble(Some(&bubble), false, Some(NotifyCategory::Messenger));

        let mut bag = resolve_paw_bag_summary_with_reminders(
            &settings, &[], now, 0.0, &[], None, &[qq_unread], None, false, true,
        );
        state.add_pending_notices(&mut bag, &settings, now.timestamp());
        assert_eq!(
            bag.items.len(),
            1,
            "messenger-alert-Qq-* 绝不能在已有 im-Qq-* 时追加第二个 QQ 图标: {:?}",
            bag.items
        );
        assert!(bag.entry_shows_dot());

        // 新到达的 QQ 消息应触发 5.5s 灵动横幅，过期后不再重复弹出，但清空后再次到来仍会弹出
        let (live, _, _) = state.step_notice_lifecycle(&ctx, &bag, true, 0.1, false, true);
        let live = live.expect("new QQ alert should trigger collapsed capsule live banner");
        assert_eq!(live.icon, PawBagIcon::Qq);
        assert_eq!(live.title, "QQ有新消息");
        assert_eq!(live.action_label, "查看");

        // 推进 6s 让横幅自然折叠
        let (after_expire, _, _) = state.step_notice_lifecycle(&ctx, &bag, true, 6.0, false, true);
        assert!(after_expire.is_none(), "live banner should fold back after 5.5s");
        // 同条通知尚在队列时不应反复重弹
        let (no_retrigger, _, _) = state.step_notice_lifecycle(&ctx, &bag, true, 0.1, false, true);
        assert!(no_retrigger.is_none());

        // 清空后再来新 QQ 通知，应重新触发横幅
        state.sync_active_bubble(None, false, None);
        let _ = state.step_notice_lifecycle(&ctx, &bag, true, 0.1, false, true);
        state.sync_active_bubble(Some(&bubble), false, Some(NotifyCategory::Messenger));
        let (re_arrived, _, _) = state.step_notice_lifecycle(&ctx, &bag, true, 0.1, false, true);
        assert!(re_arrived.is_some(), "fresh QQ alert after clear must re-arm live banner");
    }

    #[test]
    fn short_system_status_is_live_only_and_refreshes_in_place() {
        use crate::care::notify_queue::NotifyCategory;
        let ctx = egui::Context::default();
        let now = Local::now();
        let settings = Settings::default();
        let mut state = PawPanelState::default();
        state.reminders_managed = true;
        let bag = || resolve_paw_bag_summary_with_reminders(
            &settings, &[], now, 0.0, &[], None, &[], None, false, true,
        );
        let mut status = SpeechBubble {
            title: "音量增大".to_owned(), body: "系统音量 45%".to_owned(),
            action_label: None, action: None, remaining_secs: 3.4, is_messenger_alert: false,
        };
        state.reminder_dispatch_key = Some("system-volume".to_owned());
        state.sync_active_bubble(Some(&status), false, Some(NotifyCategory::SystemVolume));
        state.retain_one_shot_notice(now.date_naive());
        let mut passive = bag();
        state.add_pending_notices(&mut passive, &settings, now.timestamp());
        assert!(passive.items.is_empty());
        state.bag_is_presenting = true;
        let mut live_bag = bag();
        state.add_pending_notices(&mut live_bag, &settings, now.timestamp());
        let shown = state.step_notice_lifecycle(&ctx, &live_bag, true, 0.2, false, true).0.unwrap();
        assert_eq!(shown.icon, PawBagIcon::Volume);
        state.live_notice_remaining = 0.1;
        status.body = "系统音量 50%".to_owned();
        state.sync_active_bubble(Some(&status), false, Some(NotifyCategory::SystemVolume));
        let shown = state.step_notice_lifecycle(&ctx, &live_bag, true, 0.2, false, true).0.unwrap();
        assert_eq!(shown.key, "system-volume");
        assert_eq!(shown.summary, "系统音量 50%");
        state.sync_active_bubble(None, false, None);
        let mut finished = bag();
        state.add_pending_notices(&mut finished, &settings, now.timestamp());
        assert!(finished.items.is_empty());
    }

    #[test]
    fn passive_pending_entry_survives_without_a_banner() {
        use crate::care::notify_queue::NotifyCategory;
        use crate::config::{PersistedReminder, ReminderRoute};
        use crate::ui::stage_view::SpeechBubble;

        let ctx = egui::Context::default();
        let now = Local::now();
        let mut settings = Settings::default();
        settings.reminder_routing.default = ReminderRoute::Pet;
        let mut state = PawPanelState::default();
        state.reminders_managed = true;
        let water = [PersistedReminder {
            id: "water-due".to_owned(),
            summary: "喝口水".to_owned(),
            created_unix: now.timestamp(),
            expires_unix: now.timestamp() + 600,
            ..Default::default()
        }];
        let summary = |reminders| resolve_paw_bag_summary_with_reminders(
            &settings, reminders, now, 0.0, &[], None, &[], None, false, true,
        );

        let bubble = SpeechBubble {
            title: "外设需要充电".to_owned(),
            body: "无线外设低电量预警".to_owned(),
            action_label: None,
            action: None,
            remaining_secs: 18.0,
            is_messenger_alert: false,
        };
        state.reminder_dispatch_key = Some("low-battery".to_owned());
        state.sync_active_bubble(Some(&bubble), true, Some(NotifyCategory::Battery));
        state.retain_one_shot_notice(now.date_naive());
        state.update_routed_popover(true, Some(Instant::now()));
        assert!(!state.notice_popover_open);

        let mut bag = summary(&water[..]);
        state.add_pending_notices(&mut bag, &settings, now.timestamp());
        assert_eq!(bag.icon, PawBagIcon::Water);
        assert_eq!(bag.items.len(), 2);
        assert!(state.step_notice_lifecycle(&ctx, &bag, true, 0.02, false, true).0.is_none());
        state.toggle_notice_popover(Some("rem-water-due"));
        assert!(state.step_notice_lifecycle(&ctx, &bag, true, 0.02, false, false).0.is_none());
        assert!(state.notice_popover_open);

        // Another category can still present its own banner while water stays passive.
        state.toggle_notice_popover(Some("rem-water-due"));
        state.bag_is_presenting = true;
        let live = state.step_notice_lifecycle(&ctx, &bag, true, 0.02, false, true).0.unwrap();
        assert_eq!(live.key, "low-battery");
        assert_eq!(bag.items[0].key, "rem-water-due");

        state.sync_active_bubble(None, false, None);
        state.bag_is_presenting = false;
        let mut bag = summary(&water[..0]);
        state.add_pending_notices(&mut bag, &settings, now.timestamp());
        assert_eq!(bag.icon, PawBagIcon::Battery);
        assert_eq!(bag.items[0].action_label, "知道了");

        let mut out = PawFrameOutput::default();
        state.execute_reminder_item(bag.items[0].clone(), PawTab::Water, false, &mut false, &mut out);
        assert!(matches!(out.commands.as_slice(),
            [StageCommand::DismissReminder { id }] if id == "low-battery"));
        state.forget_retained_notice("low-battery");
        let mut bag = summary(&water[..0]);
        state.add_pending_notices(&mut bag, &settings, now.timestamp());
        assert!(bag.items.is_empty());
    }

    #[test]
    fn asymmetric_panel_anim_and_size_formatting() {
        let mut t_open = 0.0;
        step_panel_anim(&mut t_open, true, 0.04, false);
        let mut t_close = 1.0;
        step_panel_anim(&mut t_close, false, 0.04, false);
        // Close advances faster than open for identical dt.
        assert!((1.0 - t_close) > t_open);
        assert!((ease_out_cubic(1.0) - 1.0).abs() < 1e-5);
        assert_eq!(format_file_size_short(512), "512 B");
        assert_eq!(format_file_size_short(2048), "2 KB");
        assert_eq!(format_file_size_short(1_572_864), "1.5 MB");
    }

    #[test]
    fn plugin_panel_state_lifecycle_bubble_action_and_height_clamping() {
        let mut state = PawPanelState::default();
        assert_eq!(state.active_plugin_id, None);
        assert!(state.plugin_panels().is_empty());
        assert!(state.plugin_capsules().is_empty());

        let snap = pawkit_core::PluginPanelSnapshot {
            plugin_id: "sample-ext".into(),
            name: "示例扩展".into(),
            tree: pawkit_core::WidgetTree {
                title: "示例扩展".into(),
                subtitle: None,
                nodes: vec![
                    pawkit_core::WidgetNode::Header {
                        text: "状态".into(),
                        subtitle: None,
                    },
                    pawkit_core::WidgetNode::Banner {
                        text: "一切正常".into(),
                        tone: pawkit_core::WidgetTone::Sage,
                    },
                ],
            },
            status_text: "运行中".into(),
        };
        let capsule = (
            "sample-ext".to_owned(),
            pawkit_core::CapsuleSummary {
                text: "OK".into(),
                tone: pawkit_core::WidgetTone::Sage,
            },
        );
        state.set_plugin_panels(vec![snap], vec![capsule]);
        assert_eq!(state.plugin_panels().len(), 1);
        assert_eq!(state.plugin_capsules().len(), 1);

        state.open_plugin_panel("sample-ext".into());
        assert!(state.open);
        assert_eq!(state.active_plugin_id.as_deref(), Some("sample-ext"));

        let settings = Settings::default();
        let daily = DailyState::default();
        let weather = WeatherPairSnapshot::default();
        let clip_svc = SafeClipboardService::start(false, || {});
        let sz = state.compute_adaptive_panel_size_for_bag_pt(
            &settings,
            &daily,
            Local::now(),
            Pomodoro::Idle,
            &weather,
            &clip_svc,
            &[],
            None,
            None,
            None,
            0,
        );
        let d_s = stage_ui_scale(settings.stage_scale).min(1.08);
        assert!(sz.y >= 156.0 * d_s && sz.y <= 260.0 * d_s);
        assert!(sz.y <= 320.0 * d_s);

        // set_reminders_page(true), open_with_tab, close, and plugin removal all clear active_plugin_id
        state.set_reminders_page(true);
        assert_eq!(state.active_plugin_id, None);
        assert!(!state.reminders_page_open, "待处理提醒页面已移除，不再切入收件箱页");

        // 首次打开采用默认页；切页收起后再次打开应记住上次页面，不再重置到第一页
        let mut remember = PawPanelState::default();
        remember.toggle(PawTab::Music);
        assert!(remember.open);
        assert_eq!(remember.active_tab, PawTab::Music);
        remember.remember_active_tab(PawTab::Calendar);
        remember.close();
        assert!(!remember.open);
        remember.toggle(PawTab::Music);
        assert!(remember.open);
        assert_eq!(remember.active_tab, PawTab::Calendar);
        remember.open_with_tab(Some(PawTab::AiQuota), PawTab::Music);
        remember.close();
        remember.open_with_tab(None, PawTab::Music);
        assert_eq!(remember.active_tab, PawTab::AiQuota);

        state.open_plugin_panel("sample-ext".into());
        state.open_with_tab(Some(PawTab::Todo), PawTab::Music);
        assert_eq!(state.active_plugin_id, None);

        state.open_plugin_panel("sample-ext".into());
        state.close();
        assert_eq!(state.active_plugin_id, None);

        state.open_plugin_panel("sample-ext".into());
        state.set_plugin_panels(Vec::new(), Vec::new());
        assert_eq!(state.active_plugin_id, None);

        // BubbleAction::PluginAction <-> PawBagAction::PluginAction <-> StageCommand::InvokePluginAction
        let bubble = SpeechBubble {
            title: "外部插件通知".into(),
            body: "检测到新事件".into(),
            action_label: Some("处理".into()),
            action: Some(BubbleAction::PluginAction {
                plugin_id: "sample-ext".into(),
                action_id: "ack".into(),
                payload: Some("42".into()),
            }),
            remaining_secs: 8.0,
            is_messenger_alert: false,
        };
        state.sync_active_bubble(Some(&bubble), false, None);
        let synced = state
            .synced_bubble_notice
            .clone()
            .expect("plugin bubble should sync into paw bag");
        assert_eq!(
            synced.action,
            PawBagAction::PluginAction {
                plugin_id: "sample-ext".into(),
                action_id: "ack".into(),
                payload: Some("42".into()),
            }
        );
        let mut out = PawFrameOutput::default();
        state.execute_bag_action(synced.action, PawTab::Music, false, &mut false, &mut out);
        assert!(matches!(
            out.commands.as_slice(),
            [StageCommand::InvokePluginAction { plugin_id, action_id, payload }]
                if plugin_id == "sample-ext" && action_id == "ack" && payload.as_deref() == Some("42")
        ));
    }

    #[test]
    fn desktop_paw_panel_stays_open_on_escape_and_outside_click_during_ime() {
        let ctx = egui::Context::default();
        crate::ui::theme::install_fonts_and_theme(&ctx);
        let settings = Settings {
            paw_anchor_mode: PawAnchorMode::BesideCat,
            paw_reduce_motion: true,
            ..Settings::default()
        };
        let mut daily = DailyState::default();
        let weather = WeatherPairSnapshot::default();
        let clip_svc = SafeClipboardService::start(false, || {});
        let mask = AlphaMask128::default();
        let now = Local::now();
        let bounds = Rect::from_min_size(Pos2::ZERO, Vec2::new(480.0, 420.0));
        let cat_rect = Rect::from_min_size(Pos2::new(20.0, 260.0), Vec2::new(110.0, 120.0));

        let mut state = PawPanelState::default();
        state.open_with_tab(Some(PawTab::Todo), PawTab::Todo);

        let key_press = |key| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        let mut run = |events, cursor, pointer_pressed| {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(bounds),
                    focused: true,
                    events,
                    ..Default::default()
                },
                |ctx| {
                    let _ = state.render_desktop_paw(
                        ctx,
                        PawDesktopInput {
                            now,
                            settings: &settings,
                            daily: &mut daily,
                            pomo: Pomodoro::Idle,
                            sedentary_secs: 0.0,
                            weather: &weather,
                            clip_svc: &clip_svc,
                            recent_otps: &[],
                            media: None,
                            lyrics: None,
                            calendar: None,
                            unreads: &[],
                            active_bubble_kind: None,
                            floating_owns_paw: false,
                            gesture_owns_click: false,
                            stage_bounds: bounds,
                            cat_win_x: cat_rect.center().x,
                            cat_world_x: cat_rect.center().x,
                            cam_shift: Vec2::ZERO,
                            cat_rect,
                            visible_cat_rect: cat_rect,
                            cat_mask_rect: cat_rect,
                            cat_mask: &mask,
                            dock_paw_anchor: None,
                            roll_clearance: false,
                            cat_at_rest: true,
                            ground_in_win: cat_rect.bottom(),
                            docked: None,
                            near_cat: true,
                            paw_avoid_rects: &[],
                            desktop_paw_layout: None,
                            approaching_right_edge: false,
                            work_area_px: None,
                            ppp: 1.0,
                            cursor_in_window: cursor,
                            pointer_pressed,
                            pointer_down: pointer_pressed,
                            hover_suppressed: false,
                            dt_anim: 0.016,
                            life_time: 1.0,
                            ui_s: 1.0,
                        },
                    );
                },
            );
            state.open
        };

        assert!(run(vec![], None, false));

        assert!(
            run(
                vec![
                    egui::Event::Ime(egui::ImeEvent::Enabled),
                    egui::Event::Ime(egui::ImeEvent::Preedit("ni".into())),
                    key_press(Key::Escape),
                ],
                None,
                false,
            ),
            "Escape during IME preedit must not collapse panel"
        );

        assert!(
            run(vec![], Some(Pos2::new(2.0, 2.0)), true),
            "Outside click during IME composition must not collapse panel"
        );

        assert!(
            run(
                vec![
                    egui::Event::Ime(egui::ImeEvent::Disabled),
                    key_press(Key::Escape),
                ],
                None,
                false,
            ),
            "Escape on the IME closing frame must not collapse panel"
        );

        assert!(
            !run(vec![key_press(Key::Escape)], None, false),
            "Plain Escape after IME ends should close panel"
        );
    }

    #[test]
    fn eleven_standard_tabs_share_unified_168pt_height_without_overflow_stretch() {
        use crate::assist::ai_quota::{AiAccount, AiProvider};
        use crate::assist::mail_otp::{MailProvider, OtpDelivery};
        use crate::assist::safe_clipboard::ClipEntry;
        use crate::care::CityWeather;
        use crate::config::TodoItem;
        use crate::shell::native_stage::{resolve_top_paw_canvas, MonitorWorkArea};

        let ctx = egui::Context::default();
        crate::ui::theme::install_fonts_and_theme(&ctx);
        let now = Local::now();

        let mut settings = Settings::default();
        settings.stage_scale = 1.0;
        settings.paw_anchor_mode = PawAnchorMode::TopFixed;
        settings.safe_clipboard_enabled = true;
        settings.mail_otp.enabled = true;
        settings.mail_otp.provider = MailProvider::Qq;
        settings.mail_otp.email = "demo@qq.com".into();
        settings.ai_quota.enabled = true;
        settings.ai_quota.accounts.push(AiAccount {
            id: "acc-1".into(),
            provider: AiProvider::default(),
            alias: "Codex".into(),
            enabled: true,
            ..Default::default()
        });
        settings.weather_enabled = true;
        settings.stock_watch.enabled = true;

        let mut daily = DailyState::default();
        for idx in 1..=5 {
            daily.todos.push(TodoItem::new(format!("测试待办 #{idx}"), 0));
        }
        for idx in 1..=4 {
            daily
                .shelf_files
                .push(std::path::PathBuf::from(format!("C:\\temp\\doc_{idx}.txt")));
        }

        let clip_svc = SafeClipboardService::start(true, || {});
        {
            let mut st = clip_svc.lock();
            for idx in 1..=6 {
                st.items.push(ClipEntry {
                    text: format!("剪贴板历史条目 #{idx} - 用于验证三行紧凑列表"),
                    at: "13:50".into(),
                    pinned: idx == 1,
                    source_app: String::new(),
                    copied_at: Some(now.timestamp() - idx * 10),
                    image: None,
                });
            }
        }

        let otps: Vec<OtpDelivery> = (1..=4)
            .map(|idx| OtpDelivery {
                code: format!("48291{idx}"),
                sender: format!("GitHub #{idx}"),
                subject: "Verification code".into(),
                received_hhmm: "13:50".into(),
                arrived_at: Instant::now(),
                copied: false,
            })
            .collect();
        let media = MediaSnapshot {
            title: "新·与天齐".into(),
            artist: "Echo艾歌".into(),
            source: "网易云音乐".into(),
            playing: true,
            has_timeline: true,
            position_secs: 110.0,
            duration_secs: 135.0,
            volume: Some((88, false)),
            ..Default::default()
        };
        let weather = WeatherPairSnapshot {
            office: Some(CityWeather {
                city: "杭州".into(),
                temp_c: 17.0,
                apparent_c: 16.0,
                wmo_code: 1,
                is_day: Some(true),
                humidity_pct: Some(60),
                wind_kmh: Some(8.0),
                ..Default::default()
            }),
            ..Default::default()
        };

        let placement = resolve_top_paw_canvas(
            0.5,
            Some(0),
            &[MonitorWorkArea {
                index: 0,
                work_area: (0, 0, 1920, 1040),
                scale_factor_x100: 100,
                primary: true,
            }],
        );
        let screen =
            Rect::from_min_size(Pos2::ZERO, Vec2::new(placement.win_w_pt, placement.win_h_pt));

        let standard_tabs = [
            PawTab::Music,
            PawTab::Todo,
            PawTab::Water,
            PawTab::Focus,
            PawTab::Sedentary,
            PawTab::Shelf,
            PawTab::Clipboard,
            PawTab::Mail,
            PawTab::AiQuota,
            PawTab::Care,
            PawTab::Wireless,
            PawTab::Toolbox,
        ];
        let expected_h = 168.0 + 10.0;

        let mut panel = PawPanelState::default();
        panel.open = true;
        panel.panel_t = 1.0;

        for tab in standard_tabs {
            panel.active_tab = tab;
            panel.lyrics_expanded = false;
            panel.music_volume_open = false;
            panel.water_beads_view = false;
            panel.current_panel_size_pt = None;

            for step in 0..3 {
                let t = 0.1 + step as f64 * 0.05;
                let _ = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(screen),
                        time: Some(t),
                        ..Default::default()
                    },
                    |c| {
                        let _ = panel.render_top_fixed(
                            c,
                            TopFixedPawInput {
                                now,
                                settings: &settings,
                                daily: &mut daily,
                                pomo: Pomodoro::Idle,
                                sedentary_secs: 0.0,
                                weather: &weather,
                                clip_svc: &clip_svc,
                                recent_otps: &otps,
                                media: Some(&media),
                                lyrics: None,
                                calendar: None,
                                unreads: &[],
                                active_bubble_kind: None,
                                gesture_owns_click: false,
                                is_top_fixed_mode: true,
                                top_presents: false,
                                placement,
                                cursor_in_window: None,
                                pointer_pressed: false,
                                pointer_down: false,
                                dt_anim: 0.05,
                                life_time: t as f32,
                            },
                        );
                    },
                );
            }

            let actual = panel.compute_adaptive_panel_size_pt(
                &settings,
                &daily,
                now,
                Pomodoro::Idle,
                &weather,
                &clip_svc,
                &otps,
                Some(&media),
                None,
                None,
            );
            assert!(
                (actual.y - expected_h).abs() <= 0.6,
                "标准页面 {tab:?} 渲染实测后应稳定在统一高度 {expected_h}pt，实际为 {:.2}pt",
                actual.y
            );
        }

        // 天气 / 日程 / 股市保持各自高页高度（小工具页与音乐等标准页保持统一高度）
        for (tab, min_h) in [
            (PawTab::Calendar, 200.0),
            (PawTab::Weather, 240.0),
            (PawTab::Stock, 250.0),
        ] {
            panel.active_tab = tab;
            let sz = panel.compute_adaptive_panel_size_pt(
                &settings,
                &daily,
                now,
                Pomodoro::Idle,
                &weather,
                &clip_svc,
                &otps,
                Some(&media),
                None,
                None,
            );
            assert!(
                sz.y >= min_h,
                "保留高页 {tab:?} 高度应 >= {min_h}pt，实际 {:.2}pt",
                sz.y
            );
        }
    }
}
