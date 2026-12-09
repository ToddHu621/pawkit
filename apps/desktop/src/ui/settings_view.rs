//! Settings window with persistent page routes, cross-page search, and page-specific controls.

use crate::assist::mail_otp::MailStatusSnapshot;
use crate::assist::safe_clipboard::SafeClipboardService;
use crate::assist::{open_file_or_reveal, BtDevice};
use crate::care::WeatherPairSnapshot;
use crate::config::{DailyState, PawColor, PawPreset, PawTab, Settings, SettingsTheme};
use crate::app::petpacks::InstalledPetPackList;
use crate::ui::settings_view::widgets::collapsible_drawer_header;
use crate::ui::settings_window::{
    SettingsWindowMemory, SETTINGS_DEFAULT_SIZE, SETTINGS_MIN_SIZE,
};
use crate::ui::stage_view::StageCommand;
use crate::ui::theme::{
    animated_switch, app_viewport_icon, brand_logo_texture, number_stepper,
    paint_search_icon, segmented_control, settings_dropdown, settings_primary_button,
    settings_scoped_style, sfont, sfont_w, status_pill, themed_chip_button, SettingsPalette,
    TypeRole, Weight,
};
use chrono::{DateTime, Local};
use eframe::egui::{
    self, Color32, Key, Pos2, Sense, Stroke, StrokeKind, Vec2, ViewportBuilder, ViewportClass,
    ViewportCommand, ViewportId,
};

mod ai_quota_settings;
mod avoidance_picker;
mod cards_calendar_account;
mod cards_health;
mod cards_notify;
mod cards_paw;
mod cards_pet;
mod cards_system;
mod cards_tools;
mod directory_ui;
mod navigation;
mod office_colors;
mod overview_ui;
mod plugin_manager;
mod widgets;

use directory_ui::SettingsContent;
#[allow(unused_imports)]
use navigation::page_for;
use navigation::SettingGroup;
pub(super) use widgets::{settings_card, settings_card_with_action};
use widgets::{
    card_divider, danger_chip_button, date_field_with_validation, fixed_field_label,
    paint_hourly_water_bars, paint_paw_swatch_tile, reset_stage_to_corner, responsive_two_cols,
    setting_control_row, setting_switch_row,
};

pub const SETTINGS_PAGE_COUNT: usize = navigation::PAGES.len();

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingsSection {
    Hydration,
    Sedentary,
    FocusTimer,
    PetCare,
    BagPosition,
    ReminderRouting,
    IslandSound,
    Wireless,
    PetProfile,
    PetDisplay,
    PetCharacter,
    PetActions,
    BagPages,
    Capsule,
    DesktopTheme,
    About,
    Weather,
    Mail,
    Lyrics,
    Calendar,
    Clipboard,
    Todos,
    Shelf,
    AiQuota,
    AiSessions,
    McpControl,
    StockWatch,
    PerfMonitor,
    LyricsAndCalendar,
    TasksAndFiles,
    Plugins,
}

pub struct SettingsBookUi {
    pub open: bool,
    pub active_tab: usize,
    pub focus_requested: bool,
    pub search_query: String,
    pub new_care_title: String,
    pub new_care_days: u32,
    pub new_todo_text: String,
    pub new_todo_mask: u8,
    todo_editing_idx: Option<usize>,
    todo_edit_text: String,
    todo_edit_mask: u8,
    pub mail_password_draft: String,
    pub show_mail_password: bool,
    mail_connection: Option<cards_notify::MailConnectionDraft>,
    mail_saved_cred_cache: Option<(String, bool)>,
    pub petpack_notice: String,
    pub(crate) petpack_loading: bool,
    petpacks: InstalledPetPackList,
    pub(super) petpack_downloader: crate::app::petpacks::PetPackDownloadManager,
    paw_hex_draft: String,
    paw_hex_error: Option<String>,
    save_feedback: Option<(bool, String, std::time::Instant)>,
    danger_confirm: Option<(String, std::time::Instant)>,
    draft_scale_pct: Option<i32>,
    last_applied_dark: Option<bool>,
    window_memory: SettingsWindowMemory,
    pub(crate) on_overview: bool,
    recent_details: Vec<SettingGroup>,
    directory_detail: Option<SettingGroup>,
    directory_history: Vec<directory_ui::DirectoryLocation>,
    expanded_groups: std::collections::HashSet<SettingGroup>,
    pending_locate: Option<(SettingGroup, std::time::Instant, bool)>,
    located_group: Option<SettingGroup>,
    directory_scroll: f32,
    restore_scroll: Option<f32>,
    directory_focus: Option<egui::Id>,
    directory_opened_at: Option<std::time::Instant>,
    search_submit: bool,
    actions_drawer_open: bool,
    paw_custom_color_open: bool,
    office_colors: office_colors::OfficeColorsUi,
    overview_desk_preview: crate::ui::office::desk::DeskColorPreview,
    reminder_routing_open: bool,
    weather_dirty_since: Option<std::time::Instant>,
    office_city_search: crate::care::CitySearch,
    home_city_search: crate::care::CitySearch,
    calendar_connection: Option<cards_tools::CalendarConnectionUi>,
    calendar_url_dirty_since: Option<std::time::Instant>,
    folder_picker_rx: Option<std::sync::mpsc::Receiver<Option<std::path::PathBuf>>>,
    ics_picker_rx: Option<std::sync::mpsc::Receiver<Option<std::path::PathBuf>>>,
    sound_wav_picker_rx: Option<std::sync::mpsc::Receiver<Option<std::path::PathBuf>>>,
    local_sound_files_cache: Option<(std::time::Instant, Vec<String>)>,
    sound_check_cache: Option<(
        crate::config::IslandSoundSource,
        String,
        String,
        std::time::Instant,
        crate::assist::island_sound::SoundPathCheck,
    )>,
    avoidance_picker: avoidance_picker::AvoidancePicker,
    ai_quota_draft: ai_quota_settings::AiQuotaDraftState,
    pub(crate) capsule_timer: Option<u32>,
    pub(crate) capsule_media_playing: bool,
    pub(crate) calendar_sync_summary: Option<String>,
    pub ai_quota_snap: crate::assist::ai_quota::AiQuotaStateSnapshot,
    pub ai_sessions_snap: std::sync::Arc<crate::assist::ai_sessions::AgentSessionSnapshot>,
    pub stock_snap: std::sync::Arc<crate::assist::stock_watch::StockStateSnapshot>,
    pub update_snap: crate::app::updater::UpdateUiSnapshot,
    pub plugins_snap: pawkit_core::PluginRegistrySnapshot,
    pub plugin_load_errors: Vec<(String, String)>,
    pub theme_packs: Vec<pawkit_core::PawThemePack>,
    pub theme_load_errors: Vec<(String, String)>,
    dismissed_alert_keys: std::collections::HashSet<String>,
    overview_alerts_expanded: bool,
    plugin_preview_id: Option<String>,
    pending_plugin_settings: Option<String>,
    plugin_filter_query: String,
    clip_ignore_draft: String,
    clip_snippet_title_draft: String,
    clip_snippet_text_draft: String,
}

impl Default for SettingsBookUi {
    fn default() -> Self {
        Self {
            open: false,
            active_tab: 0,
            focus_requested: false,
            search_query: String::new(),
            new_care_title: String::new(),
            new_care_days: 30,
            new_todo_text: String::new(),
            new_todo_mask: 0, // 默认单次，避免临时任务误建为长期循环
            todo_editing_idx: None,
            todo_edit_text: String::new(),
            todo_edit_mask: 0,
            mail_password_draft: String::new(),
            show_mail_password: false,
            mail_connection: None,
            mail_saved_cred_cache: None,
            petpack_notice: String::new(),
            petpack_loading: false,
            petpacks: InstalledPetPackList::default(),
            petpack_downloader: crate::app::petpacks::PetPackDownloadManager::default(),
            paw_hex_draft: PawColor::default().to_hex(),
            paw_hex_error: None,
            save_feedback: None,
            danger_confirm: None,
            draft_scale_pct: None,
            last_applied_dark: None,
            window_memory: SettingsWindowMemory::load(),
            on_overview: false,
            recent_details: Vec::new(),
            directory_detail: None,
            directory_history: Vec::new(),
            expanded_groups: std::collections::HashSet::new(),
            pending_locate: None,
            located_group: None,
            directory_scroll: 0.0,
            restore_scroll: None,
            directory_focus: None,
            directory_opened_at: None,
            search_submit: false,
            actions_drawer_open: false,
            paw_custom_color_open: false,
            office_colors: office_colors::OfficeColorsUi::default(),
            overview_desk_preview: crate::ui::office::desk::DeskColorPreview::default(),
            reminder_routing_open: false,
            weather_dirty_since: None,
            office_city_search: crate::care::CitySearch::default(),
            home_city_search: crate::care::CitySearch::default(),
            calendar_connection: None,
            calendar_url_dirty_since: None,
            folder_picker_rx: None,
            ics_picker_rx: None,
            sound_wav_picker_rx: None,
            local_sound_files_cache: None,
            sound_check_cache: None,
            avoidance_picker: avoidance_picker::AvoidancePicker::default(),
            ai_quota_draft: ai_quota_settings::AiQuotaDraftState::default(),
            capsule_timer: None,
            capsule_media_playing: false,
            calendar_sync_summary: None,
            ai_quota_snap: crate::assist::ai_quota::AiQuotaStateSnapshot::default(),
            ai_sessions_snap: std::sync::Arc::default(),
            stock_snap: std::sync::Arc::new(crate::assist::stock_watch::StockStateSnapshot::default()),
            update_snap: crate::app::updater::UpdateUiSnapshot::default(),
            plugins_snap: pawkit_core::PluginRegistrySnapshot::default(),
            plugin_load_errors: Vec::new(),
            theme_packs: Vec::new(),
            theme_load_errors: Vec::new(),
            dismissed_alert_keys: std::collections::HashSet::new(),
            overview_alerts_expanded: false,
            plugin_preview_id: None,
            pending_plugin_settings: None,
            plugin_filter_query: String::new(),
            clip_ignore_draft: String::new(),
            clip_snippet_title_draft: String::new(),
            clip_snippet_text_draft: String::new(),
        }
    }
}

#[derive(Default)]
pub struct SettingsSyncFlags {
    pub settings_changed: bool,
    pub(crate) window_closed: bool,
    pub(crate) save_now: bool,
    pub schedule_changed: bool,
    pub weather_changed: bool,
    pub mail_changed: bool,
    pub clipboard_changed: bool,
    pub lyrics_changed: bool,
    pub calendar_changed: bool,
    pub ai_quota_changed: bool,
    pub ai_sessions_changed: bool,
    pub stock_watch_changed: bool,
    pub plugins_changed: bool,
    pub theme_pack_changed: bool,
    pub reset_position: bool,
    pub toggle_autostart: Option<bool>,
    pub extra_commands: Vec<StageCommand>,
}

impl SettingsBookUi {
    pub(crate) fn set_save_feedback(&mut self, ok: bool, message: impl Into<String>) {
        self.save_feedback = Some((ok, message.into(), std::time::Instant::now()));
    }

    pub(crate) fn sync_drafts_from_settings(&mut self, settings: &Settings) {
        self.paw_hex_draft = settings.paw_custom_color.to_hex();
        self.paw_hex_error = None;
        self.paw_custom_color_open = false;
        self.office_colors.close();
    }

    pub(crate) fn report_save_result(&mut self, result: &Result<(), String>) {
        let now = std::time::Instant::now();
        match result {
            Ok(()) => {
                if self.save_feedback.as_ref().is_none_or(|(_, message, at)| {
                    let keep_banner = message.starts_with("已切换「")
                        || message.starts_with("已导出配置")
                        || message.starts_with("已导入配置");
                    !keep_banner || now.duration_since(*at) >= std::time::Duration::from_secs(4)
                }) {
                    self.save_feedback = Some((true, "设置已保存".into(), now));
                }
            }
            Err(err) => {
                self.save_feedback = Some((false, format!("保存失败：{err}"), now));
            }
        }
    }

    fn collapse_all_expanded(&mut self) {
        self.expanded_groups.clear();
        self.actions_drawer_open = false;
        self.paw_custom_color_open = false;
        self.office_colors.close();
        self.reminder_routing_open = false;
        self.located_group = None;
        self.pending_locate = None;
        self.directory_detail = None;
        self.directory_history.clear();
    }

    /// Open the settings window. Generic `None` lands on the Overview home page; numeric tabs remain compatible.
    pub fn request_open(&mut self, tab: Option<usize>) {
        let was_closed = !self.open;
        self.open = true;
        self.focus_requested = true;
        if was_closed {
            self.collapse_all_expanded();
        }
        if let Some(page) = tab {
            self.navigate_to(page, None);
        } else {
            self.navigate_overview();
        }
    }

    pub fn has_expanded_groups(&self) -> bool {
        !self.expanded_groups.is_empty()
            || self.actions_drawer_open
            || self.paw_custom_color_open
            || self.office_colors.open
            || self.reminder_routing_open
    }

    pub(crate) fn shows_calendar_settings(&self) -> bool {
        self.is_group_expanded(SettingGroup::Calendar) && self.search_query.is_empty()
    }

    pub fn request_open_section(&mut self, destination: SettingsSection) {
        let group = match destination {
            SettingsSection::Hydration => SettingGroup::Water,
            SettingsSection::Sedentary => SettingGroup::Sedentary,
            SettingsSection::FocusTimer => SettingGroup::Focus,
            SettingsSection::PetCare => SettingGroup::Care,
            SettingsSection::BagPosition => SettingGroup::BagPosition,
            SettingsSection::ReminderRouting => SettingGroup::ReminderRouting,
            SettingsSection::IslandSound => SettingGroup::IslandSound,
            SettingsSection::Wireless => SettingGroup::Devices,
            SettingsSection::PetProfile => SettingGroup::Profile,
            SettingsSection::PetDisplay => SettingGroup::PetDisplay,
            SettingsSection::PetCharacter => SettingGroup::Character,
            SettingsSection::PetActions => SettingGroup::Actions,
            SettingsSection::BagPages => SettingGroup::BagPages,
            SettingsSection::Capsule => SettingGroup::Capsule,
            SettingsSection::DesktopTheme => SettingGroup::DesktopTheme,
            SettingsSection::About => SettingGroup::About,
            SettingsSection::Weather => SettingGroup::Weather,
            SettingsSection::Mail => SettingGroup::Mail,
            SettingsSection::Lyrics | SettingsSection::LyricsAndCalendar => SettingGroup::Lyrics,
            SettingsSection::Calendar => SettingGroup::Calendar,
            SettingsSection::Clipboard => SettingGroup::Clipboard,
            SettingsSection::Todos | SettingsSection::TasksAndFiles => SettingGroup::Todos,
            SettingsSection::Shelf => SettingGroup::Shelf,
            SettingsSection::AiQuota => SettingGroup::Ai,
            SettingsSection::AiSessions => SettingGroup::AiSessions,
            SettingsSection::McpControl => SettingGroup::McpControl,
            SettingsSection::StockWatch => SettingGroup::StockWatch,
            SettingsSection::PerfMonitor => SettingGroup::PerfMonitor,
            SettingsSection::Plugins => SettingGroup::PluginManager,
        };
        let was_closed = !self.open;
        self.open = true;
        self.focus_requested = true;
        if was_closed {
            self.collapse_all_expanded();
        }
        self.navigate_to_group(group);
    }

    pub(crate) fn request_open_plugin(&mut self, plugin_id: String) {
        self.request_open_section(SettingsSection::Plugins);
        self.plugin_preview_id = Some(plugin_id.clone());
        self.pending_plugin_settings = Some(plugin_id);
    }

    #[allow(clippy::too_many_arguments)]
    pub fn show_if_open(
        &mut self,
        ctx: &egui::Context,
        now: DateTime<Local>,
        settings: &mut Settings,
        daily: &mut DailyState,
        weather: &WeatherPairSnapshot,
        clip_svc: &SafeClipboardService,
        mail_snap: &MailStatusSnapshot,
        bt_devices: &[BtDevice],
        autostart: bool,
        compat_running: bool,
    ) -> SettingsSyncFlags {
        let mut flags = SettingsSyncFlags::default();
        self.poll_path_pickers(settings, &mut flags);
        self.poll_debounced_syncs(ctx, &mut flags);
        if !self.open {
            self.collapse_all_expanded();
            self.cancel_mail_connection();
            self.ai_quota_draft.close_composer();
            self.calendar_connection = None;
            if self.weather_dirty_since.take().is_some() {
                flags.weather_changed = true;
            }
            if self.calendar_url_dirty_since.take().is_some() {
                flags.calendar_changed = true;
            }
            flags.window_closed = self.window_memory.mark_closed();
            self.draft_scale_pct = None;
            return flags;
        }

        let viewport_id = ViewportId::from_hash_of("peeko_settings_book_v1");
        let mut builder = ViewportBuilder::default()
            .with_title("小兜 · Pawkit · 设置")
            .with_inner_size(SETTINGS_DEFAULT_SIZE)
            .with_min_inner_size(SETTINGS_MIN_SIZE);
        if let Some(icon) = app_viewport_icon() {
            builder = builder.with_icon(icon);
        }

        let first_open = self.window_memory.mark_open();
        if first_open {
            self.paw_hex_draft = settings.paw_custom_color.to_hex();
            self.paw_hex_error = None;
            self.paw_custom_color_open = settings.paw_preset == PawPreset::Custom;
            self.mail_saved_cred_cache = None;
        }
        let want_focus = std::mem::take(&mut self.focus_requested) || first_open;
        let mut close_requested = false;

        ctx.show_viewport_immediate(viewport_id, builder, |vctx, class| {
            let pal = SettingsPalette::resolve(settings.settings_theme, vctx);
            let mut scoped_style = settings_scoped_style(&vctx.style(), &pal);
            if settings.paw_reduce_motion {
                scoped_style.animation_time = 0.0;
            }
            if class != ViewportClass::Embedded {
                let restored = first_open && self.window_memory.restore(vctx);
                if !restored {
                    self.window_memory.observe(vctx);
                }
                if self.last_applied_dark != Some(pal.dark) || first_open {
                    self.last_applied_dark = Some(pal.dark);
                    vctx.send_viewport_cmd(ViewportCommand::SetTheme(if pal.dark {
                        egui::SystemTheme::Dark
                    } else {
                        egui::SystemTheme::Light
                    }));
                }
                if settings.settings_theme == SettingsTheme::System {
                    vctx.request_repaint_after(std::time::Duration::from_secs(1));
                }
                if want_focus {
                    vctx.send_viewport_cmd(ViewportCommand::Visible(true));
                    vctx.send_viewport_cmd(ViewportCommand::Minimized(false));
                    vctx.send_viewport_cmd(ViewportCommand::Focus);
                    let _ = crate::shell::native_stage::focus_process_window_by_title(
                        "小兜 · Pawkit · 设置",
                    );
                }
            }

            if vctx.input(|i| i.viewport().close_requested()) {
                close_requested = true;
            }

            let unfocused = !vctx.input(|input| input.focused);
            if unfocused || !self.search_query.is_empty() {
                self.show_mail_password = false;
                self.ai_quota_draft.show_api_key = false;
            }
            let search_box_id = egui::Id::new("peeko_settings_search_input");
            let focus_search = vctx.input(|i| i.modifiers.command && i.key_pressed(Key::F));
            if focus_search || close_requested || unfocused {
                self.office_colors.cancel_picker();
                self.office_colors.close_unused_popup(vctx);
            }
            self.search_submit = false;
            if !vctx.viewport(|v| v.ime_owns_keys || v.ime_composing)
                && !vctx.memory(|m| m.any_popup_open())
                && !self.search_query.is_empty()
                && vctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape))
            {
                self.search_query.clear();
            }

            let mut data = SettingsContent {
                now,
                settings,
                daily,
                weather,
                clip_svc,
                mail: mail_snap,
                devices: bt_devices,
                autostart,
                compat_running,
                flags: &mut flags,
            };
            if class == ViewportClass::Embedded {
                let mut open_flag = self.open;
                let screen = vctx.screen_rect();
                let size = screen.size() - Vec2::splat(24.0);
                let width = size.x.clamp(320.0, 920.0);
                let height = size.y.clamp(240.0, 650.0);
                egui::Window::new("小兜设置")
                    .id(egui::Id::new("peeko_settings_book_embedded"))
                    .open(&mut open_flag)
                    .constrain_to(screen)
                    .default_size([width, height])
                    .max_size(size.max(Vec2::splat(1.0)))
                    .frame(
                        egui::Frame::NONE
                            .fill(pal.canvas_bg)
                            .corner_radius(11.0)
                            .stroke(Stroke::new(0.8_f32, pal.divider)),
                    )
                    .show(vctx, |ui| {
                        ui.set_style(scoped_style);
                        self.render_directory(ui, search_box_id, focus_search, &pal, &mut data);
                    });
                close_requested |= !open_flag;
            } else {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE.fill(pal.canvas_bg))
                    .show(vctx, |ui| {
                        ui.set_style(scoped_style);
                        self.render_directory(ui, search_box_id, focus_search, &pal, &mut data);
                    });
            }
            if close_requested {
                self.office_colors.cancel_picker();
            }
            self.office_colors.close_unused_popup(vctx);
        });

        if close_requested {
            self.open = false;
            self.collapse_all_expanded();
            self.cancel_mail_connection();
            self.ai_quota_draft.close_composer();
            self.calendar_connection = None;
            flags.window_closed = self.window_memory.mark_closed();
        } else {
            self.poll_ai_quota_verification(settings, &mut flags);
        }
        flags
    }

    fn render_search_input(
        &mut self,
        ui: &mut egui::Ui,
        search_box_id: egui::Id,
        focus_search: bool,
        width: f32,
        pal: &SettingsPalette,
    ) {
        let mut focused = false;
        let field = egui::Frame::NONE
            .fill(pal.input_bg)
            .corner_radius(9.0)
            .stroke(Stroke::new(0.95_f32, pal.input_border))
            .inner_margin(egui::Margin::symmetric(9, 5))
            .show(ui, |ui| {
                ui.set_width((width - 18.0).max(0.0));
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    let (icon, _) = ui.allocate_exact_size(Vec2::splat(14.0), Sense::hover());
                    paint_search_icon(ui.painter(), icon.center(), pal.muted);
                    let has_query = !self.search_query.is_empty();
                    let show_shortcut = !has_query && width >= 170.0;
                    let shortcut_galley = show_shortcut.then(|| {
                        ui.painter().layout_no_wrap(
                            "Ctrl+F".to_owned(),
                            sfont(TypeRole::Code),
                            pal.muted,
                        )
                    });
                    let trailing = if has_query {
                        24.0
                    } else if let Some(g) = &shortcut_galley {
                        g.size().x + 14.0
                    } else {
                        0.0
                    };
                    let edit_w = (ui.available_width() - trailing).max(0.0);
                    let input = ui.add_sized(
                        [edit_w, 22.0],
                        egui::TextEdit::singleline(&mut self.search_query)
                            .id(search_box_id)
                            .return_key(None)
                            .font(sfont(TypeRole::Callout))
                            .frame(false)
                            .hint_text(super::settings_view::navigation::search_placeholder(
                                crate::ui::i18n::active_locale(ui.ctx()),
                            )),
                    );
                    if focus_search {
                        input.request_focus();
                    }
                    focused = input.has_focus() || focus_search;
                    if focused && !input.changed() && !self.search_query.trim().is_empty()
                        && !ui.ctx().viewport(|v| v.ime_owns_keys || v.ime_composing)
                        && !ui.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Ime(_))))
                        && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Enter))
                    {
                        self.search_submit = true;
                        input.surrender_focus();
                    }
                    if has_query {
                        let (rect, clear) =
                            ui.allocate_exact_size(Vec2::splat(19.0), Sense::click());
                        clear.widget_info(|| {
                            egui::WidgetInfo::labeled(
                                egui::WidgetType::Button,
                                true,
                                crate::ui::i18n::l(ui.ctx(), "清空搜索", "Clear search"),
                            )
                        });
                        if clear.hovered() || clear.has_focus() {
                            ui.painter().rect_filled(rect, 9.5, pal.control_hover);
                        }
                        let stroke = Stroke::new(1.25_f32, pal.muted);
                        for slope in [-1.0, 1.0] {
                            let arm = Vec2::new(3.1, slope * 3.1);
                            ui.painter()
                                .line_segment([rect.center() - arm, rect.center() + arm], stroke);
                        }
                        if clear
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                        {
                            self.search_query.clear();
                            input.request_focus();
                        }
                    } else if let Some(g) = shortcut_galley {
                        let (rect, _) = ui.allocate_exact_size(
                            Vec2::new(g.size().x + 8.0, 18.0),
                            Sense::hover(),
                        );
                        ui.painter().rect_filled(rect, 4.5, pal.subtle_bg);
                        ui.painter().rect_stroke(
                            rect,
                            4.5,
                            Stroke::new(0.75_f32, pal.divider),
                            StrokeKind::Inside,
                        );
                        crate::ui::theme::paint_crisp_galley(
                            ui.painter(),
                            rect.center() - g.size() * 0.5,
                            g,
                            pal.muted,
                        );
                    }
                });
            });
        if focused {
            ui.painter().rect_stroke(
                field.response.rect,
                9.0,
                Stroke::new(1.35_f32, pal.caramel),
                StrokeKind::Inside,
            );
        }
    }

    fn poll_path_pickers(&mut self, settings: &mut Settings, flags: &mut SettingsSyncFlags) {
        if let Some(rx) = &self.folder_picker_rx {
            match rx.try_recv() {
                Ok(picked) => {
                    self.folder_picker_rx = None;
                    if let Some(path) = picked {
                        settings.lyrics_local_dir = path.to_string_lossy().to_string();
                        flags.lyrics_changed = true;
                        flags.settings_changed = true;
                    }
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => self.folder_picker_rx = None,
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
            }
        }
        if let Some(rx) = &self.ics_picker_rx {
            match rx.try_recv() {
                Ok(picked) => {
                    self.ics_picker_rx = None;
                    if let Some(path) = picked {
                        settings.calendar_local_ics_path = path.to_string_lossy().to_string();
                        flags.calendar_changed = true;
                        flags.settings_changed = true;
                    }
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => self.ics_picker_rx = None,
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
            }
        }
        if let Some(rx) = &self.sound_wav_picker_rx {
            match rx.try_recv() {
                Ok(picked) => {
                    self.sound_wav_picker_rx = None;
                    if let Some(path) = picked {
                        settings.island_sound.source = crate::config::IslandSoundSource::CustomPath;
                        settings.island_sound.custom_wav_path =
                            path.to_string_lossy().to_string();
                        self.sound_check_cache = None;
                        flags.settings_changed = true;
                    }
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.sound_wav_picker_rx = None;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
            }
        }
    }

    fn poll_debounced_syncs(&mut self, ctx: &egui::Context, flags: &mut SettingsSyncFlags) {
        let ime_composing = ctx.viewport(|v| v.ime_composing)
            || (self.open
                && ctx.viewport_for(
                    ViewportId::from_hash_of("peeko_settings_book_v1"),
                    |v| v.ime_composing,
                ));
        let debounce = std::time::Duration::from_millis(650);
        if let Some(since) = self.weather_dirty_since {
            if ime_composing {
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
            } else {
                let rem = debounce.saturating_sub(since.elapsed());
                if rem.is_zero() {
                    self.weather_dirty_since = None;
                    flags.weather_changed = true;
                } else {
                    ctx.request_repaint_after(rem);
                }
            }
        }
        if let Some(since) = self.calendar_url_dirty_since {
            if ime_composing {
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
            } else {
                let rem = debounce.saturating_sub(since.elapsed());
                if rem.is_zero() {
                    self.calendar_url_dirty_since = None;
                    flags.calendar_changed = true;
                } else {
                    ctx.request_repaint_after(rem);
                }
            }
        }
    }

    pub(super) fn confirm_danger_chip(
        &mut self,
        ui: &mut egui::Ui,
        key: &str,
        idle_label: &str,
        confirm_label: &str,
        pal: &SettingsPalette,
    ) -> bool {
        let window = std::time::Duration::from_millis(3500);
        if self
            .danger_confirm
            .as_ref()
            .is_some_and(|(_, at)| at.elapsed() >= window)
        {
            self.danger_confirm = None;
        }
        let armed = self.danger_confirm.as_ref().and_then(|(k, at)| {
            (k == key).then(|| window.saturating_sub(at.elapsed()))
        });
        if let Some(rem) = armed {
            ui.ctx().request_repaint_after(rem);
            let clicked = danger_chip_button(ui, confirm_label, pal).clicked();
            if clicked {
                self.danger_confirm = None;
            }
            clicked
        } else {
            if themed_chip_button(ui, idle_label, false, pal).clicked() {
                self.danger_confirm = Some((key.to_owned(), std::time::Instant::now()));
                ui.ctx().request_repaint_after(window);
            }
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ime_composing_defers_weather_debounce_until_commit() {
        let ctx = egui::Context::default();
        let mut ui = SettingsBookUi {
            weather_dirty_since: Some(
                std::time::Instant::now() - std::time::Duration::from_secs(1),
            ),
            ..Default::default()
        };

        let mut flags = SettingsSyncFlags::default();
        let _ = ctx.run(
            egui::RawInput {
                events: vec![
                    egui::Event::Ime(egui::ImeEvent::Enabled),
                    egui::Event::Ime(egui::ImeEvent::Preedit("hang".into())),
                ],
                ..Default::default()
            },
            |ctx| {
                ui.poll_debounced_syncs(ctx, &mut flags);
            },
        );
        assert!(
            !flags.weather_changed,
            "weather debounce must wait while IME is composing"
        );
        assert!(ui.weather_dirty_since.is_some());

        let mut flags_after = SettingsSyncFlags::default();
        let _ = ctx.run(
            egui::RawInput {
                events: vec![
                    egui::Event::Ime(egui::ImeEvent::Commit("杭州".into())),
                    egui::Event::Ime(egui::ImeEvent::Disabled),
                ],
                ..Default::default()
            },
            |ctx| {
                ui.poll_debounced_syncs(ctx, &mut flags_after);
            },
        );
        assert!(
            flags_after.weather_changed,
            "weather debounce should flush once IME composition finishes"
        );
        assert!(ui.weather_dirty_since.is_none());
    }
}
