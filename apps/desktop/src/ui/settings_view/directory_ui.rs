use super::navigation::{
    category_for, page_for, search_settings, RowKind, SettingGroup, CATEGORIES, PAGES,
};
use super::overview_ui::SettingsAlert;
use super::widgets::{paint_row_icon, v2_card_frame, v2_nav_row, v2_row_divider, RowIcon};
use super::*;

const SIDEBAR_CATEGORY_ORDER: [usize; 7] = [5, 0, 1, 2, 3, 4, 6];

pub(super) struct SettingsContent<'a> {
    pub(super) now: DateTime<Local>,
    pub(super) settings: &'a mut Settings,
    pub(super) daily: &'a mut DailyState,
    pub(super) weather: &'a WeatherPairSnapshot,
    pub(super) clip_svc: &'a SafeClipboardService,
    pub(super) mail: &'a MailStatusSnapshot,
    pub(super) devices: &'a [BtDevice],
    pub(super) autostart: bool,
    pub(super) compat_running: bool,
    pub(super) flags: &'a mut SettingsSyncFlags,
}

pub(super) struct DirectoryLocation {
    on_overview: bool,
    page: usize,
    detail: Option<SettingGroup>,
    located: Option<SettingGroup>,
    query: String,
    scroll: f32,
    focus: Option<egui::Id>,
}

impl SettingsBookUi {
    fn detail(&self) -> Option<SettingGroup> {
        self.directory_detail
            .filter(|&group| page_for(group) == self.active_tab)
    }

    pub(super) fn is_group_expanded(&self, group: SettingGroup) -> bool {
        self.expanded_groups.contains(&group)
    }

    pub(super) fn toggle_group_expanded(&mut self, group: SettingGroup) {
        if self.expanded_groups.remove(&group) {
            match group {
                SettingGroup::PetDisplay => self.office_colors.close(),
                SettingGroup::Mail => self.cancel_mail_connection(),
                SettingGroup::Ai => self.ai_quota_draft.close_composer(),
                SettingGroup::Calendar => self.calendar_connection = None,
                _ => {}
            }
        } else {
            self.expanded_groups.insert(group);
        }
    }

    pub(super) fn expand_group(&mut self, group: SettingGroup) {
        self.expanded_groups.insert(group);
    }

    pub(super) fn locate_effect_for(&mut self, group: SettingGroup) -> (Option<f32>, bool) {
        let Some((target, started, needs_scroll)) = self.pending_locate else {
            return (None, false);
        };
        if target != group {
            return (None, false);
        }
        let t = (started.elapsed().as_secs_f32() / 1.2).clamp(0.0, 1.0);
        if t >= 1.0 {
            self.pending_locate = None;
            return (None, false);
        }
        if needs_scroll {
            self.pending_locate = Some((target, started, false));
        }
        (Some(t), needs_scroll)
    }

    pub(super) fn navigate_overview(&mut self) {
        self.office_colors.close();
        self.cancel_mail_connection();
        self.ai_quota_draft.close_composer();
        self.calendar_connection = None;
        self.directory_history.clear();
        self.on_overview = true;
        self.active_tab = CATEGORIES[5].legacy_page;
        self.directory_detail = None;
        self.located_group = None;
        self.pending_locate = None;
        self.pending_plugin_settings = None;
        self.search_query.clear();
        self.restore_scroll = Some(0.0);
        self.directory_scroll = 0.0;
        self.directory_focus = None;
        self.directory_opened_at = Some(std::time::Instant::now());
    }

    pub(super) fn navigate_to(&mut self, page: usize, detail: Option<SettingGroup>) {
        self.directory_history.clear();
        self.on_overview = detail.is_none() && category_for(page, None) == 5;
        self.set_location(page, detail);
        if let Some(group) = detail {
            self.record_recent_detail(group);
        }
    }

    pub(super) fn navigate_to_group(&mut self, group: SettingGroup) {
        let host = group.canonical_host();
        self.directory_history.clear();
        self.apply_group_destination(host);
    }

    fn apply_group_destination(&mut self, host: SettingGroup) {
        let page = page_for(host);
        let cat = category_for(page, Some(host));
        self.on_overview = cat == 5;
        let target_page = if category_for(page, None) == cat {
            page
        } else {
            CATEGORIES[cat].legacy_page
        };
        match host.row_kind() {
            RowKind::DetailPage => {
                self.set_location(page, Some(host));
                self.located_group = None;
                self.record_recent_detail(host);
            }
            RowKind::InlineExpand => {
                self.set_location(target_page, None);
                self.restore_scroll = None;
                self.expanded_groups
                    .retain(|&g| category_for(page_for(g), Some(g)) != cat);
                self.expanded_groups.insert(host);
                self.pending_locate = Some((host, std::time::Instant::now(), true));
                self.located_group = Some(host);
                self.record_recent_detail(host);
            }
            RowKind::Plain => {
                self.set_location(target_page, None);
                self.restore_scroll = None;
                if host == SettingGroup::PawButton {
                    self.paw_custom_color_open = true;
                }
                self.pending_locate = Some((host, std::time::Instant::now(), true));
                self.located_group = Some(host);
                self.record_recent_detail(host);
            }
        }
    }

    pub(super) fn open_setting_detail(&mut self, group: SettingGroup, focus: Option<egui::Id>) {
        let host = group.canonical_host();
        let open_colors = host == SettingGroup::PetDisplay
            && super::office_colors::is_color_query(&self.search_query);
        let host_kind = host.row_kind();
        let current_cat = if self.on_overview && self.detail().is_none() {
            5
        } else {
            category_for(self.active_tab, None)
        };
        let target_cat = category_for(page_for(host), Some(host));
        let already_there = self.search_query.is_empty()
            && ((host_kind == RowKind::DetailPage && self.detail() == Some(host))
                || (host_kind != RowKind::DetailPage
                    && self.detail().is_none()
                    && current_cat == target_cat
                    && (self.located_group == Some(host) || current_cat == 5)));
        if already_there {
            if host_kind != RowKind::DetailPage {
                if host_kind == RowKind::InlineExpand {
                    self.expand_group(host);
                } else if host == SettingGroup::PawButton {
                    self.paw_custom_color_open = true;
                }
                self.located_group = Some(host);
                self.pending_locate = Some((host, std::time::Instant::now(), true));
            }
            return;
        }
        self.directory_history.push(DirectoryLocation {
            on_overview: self.on_overview,
            page: self.active_tab,
            detail: self.detail(),
            located: self.located_group,
            query: self.search_query.clone(),
            scroll: self.directory_scroll,
            focus,
        });
        self.apply_group_destination(host);
        if open_colors {
            self.office_colors.open = true;
        }
    }

    fn record_recent_detail(&mut self, group: SettingGroup) {
        self.recent_details.retain(|&g| g != group);
        self.recent_details.insert(0, group);
        self.recent_details.truncate(3);
    }

    fn set_location(&mut self, page: usize, detail: Option<SettingGroup>) {
        self.office_colors.close();
        let next_page = page.min(PAGES.len() - 1);
        let next_cat = if self.on_overview && detail.is_none() {
            None
        } else {
            Some(category_for(next_page, detail))
        };
        if next_cat != Some(4) {
            self.cancel_mail_connection();
        }
        if next_cat != Some(3) {
            self.ai_quota_draft.close_composer();
            self.calendar_connection = None;
        }
        self.active_tab = next_page;
        self.directory_detail = detail;
        self.located_group = None;
        self.pending_locate = None;
        self.pending_plugin_settings = None;
        self.search_query.clear();
        self.restore_scroll = Some(0.0);
        self.directory_scroll = 0.0;
        self.directory_focus = detail.map(|group| egui::Id::new(("settings_detail_title", group)));
        self.directory_opened_at = Some(std::time::Instant::now());
    }

    fn directory_back(&mut self, ctx: &egui::Context) {
        if !self.search_query.is_empty() {
            self.search_query.clear();
        } else if let Some(previous) = self.directory_history.pop() {
            self.on_overview = previous.on_overview;
            self.set_location(previous.page, previous.detail);
            self.located_group = previous.located;
            self.search_query = previous.query;
            self.restore_scroll = Some(previous.scroll);
            self.directory_focus = previous.focus;
        } else if let Some(detail) = self.detail() {
            self.on_overview = false;
            self.set_location(
                CATEGORIES[category_for(self.active_tab, Some(detail))].legacy_page,
                None,
            );
        }
        ctx.request_repaint();
    }

    pub(super) fn render_directory(
        &mut self,
        ui: &mut egui::Ui,
        search_id: egui::Id,
        focus_search: bool,
        pal: &SettingsPalette,
        data: &mut SettingsContent<'_>,
    ) {
        let ctx = ui.ctx().clone();
        if !ctx.viewport(|v| v.ime_owns_keys || v.ime_composing)
            && !ctx.memory(|m| m.any_popup_open())
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::ALT, Key::ArrowLeft))
        {
            self.directory_back(&ctx);
        }
        if let Some(id) = self.directory_focus.take() {
            ctx.memory_mut(|m| m.request_focus(id));
        }

        let alerts = self.collect_actionable_alerts(data);
        let has_update_dot = self
            .update_snap
            .has_unignored_update(&data.settings.ignored_update_version);

        let width = ui.available_width();
        if width >= 630.0 {
            let sidebar = if width >= 900.0 { 210.0 } else { 178.0 };
            egui::SidePanel::left("peeko_settings_directory")
                .resizable(false)
                .show_separator_line(true)
                .exact_width(sidebar)
                .frame(
                    egui::Frame::NONE
                        .fill(pal.sidebar_bg)
                        .inner_margin(egui::Margin::symmetric(13, 17)),
                )
                .show_inside(ui, |ui| {
                    self.render_directory_sidebar(
                        ui,
                        search_id,
                        focus_search,
                        has_update_dot,
                        pal,
                    )
                });
            egui::CentralPanel::default()
                .frame(
                    egui::Frame::NONE
                        .fill(pal.canvas_bg)
                        .inner_margin(egui::Margin::symmetric(26, 19)),
                )
                .show_inside(ui, |ui| self.render_directory_page(ui, pal, data, &alerts));
        } else {
            egui::Frame::NONE
                .inner_margin(egui::Margin::same(12))
                .show(ui, |ui| {
                    let search_width = ui.available_width().min(320.0);
                    self.render_search_input(ui, search_id, focus_search, search_width, pal);
                    let options: Vec<(usize, &str)> = SIDEBAR_CATEGORY_ORDER
                        .iter()
                        .map(|&idx| {
                            let label = if idx == 6 && has_update_dot {
                                "通用与扩展 · 新版本"
                            } else {
                                CATEGORIES[idx].title
                            };
                            (CATEGORIES[idx].legacy_page, label)
                        })
                        .collect();
                    let mut page =
                        CATEGORIES[category_for(self.active_tab, self.detail())].legacy_page;
                    if settings_dropdown(
                        ui,
                        "settings_section_picker",
                        &mut page,
                        &options,
                        176.0,
                        pal,
                    ) {
                        if page == CATEGORIES[5].legacy_page {
                            self.navigate_overview();
                        } else {
                            self.navigate_to(page, None);
                        }
                    }
                    ui.add_space(6.0);
                    self.render_directory_page(ui, pal, data, &alerts);
                });
        }
    }

    fn render_directory_sidebar(
        &mut self,
        ui: &mut egui::Ui,
        search_id: egui::Id,
        focus_search: bool,
        has_update_dot: bool,
        pal: &SettingsPalette,
    ) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 9.0;
            let (mark, _) = ui.allocate_exact_size(Vec2::splat(32.0), Sense::hover());
            if let Some(logo) = brand_logo_texture(ui.ctx()) {
                egui::Image::new((logo.id(), mark.size()))
                    .corner_radius(7)
                    .paint_at(ui, mark);
            }
            ui.label(
                egui::RichText::new("小兜设置")
                    .font(sfont(TypeRole::Title2))
                    .color(pal.text),
            );
        });
        ui.add_space(14.0);
        self.render_search_input(ui, search_id, focus_search, ui.available_width(), pal);
        ui.add_space(15.0);

        let searching = !self.search_query.trim().is_empty();
        let active_cat = category_for(self.active_tab, self.detail());

        egui::ScrollArea::vertical()
            .id_salt("settings_directory_scroll")
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 2.5;

                for &index in &SIDEBAR_CATEGORY_ORDER {
                    let category = &CATEGORIES[index];
                    if index == 6 {
                        sidebar_group_divider(ui, pal);
                    }
                    let selected = !searching && active_cat == index;
                    let icon = match index {
                        5 => RowIcon::Home,
                        0 => RowIcon::Nav(0),
                        1 => RowIcon::Tab(PawTab::Shelf),
                        2 => RowIcon::Bell,
                        3 => RowIcon::Nav(3),
                        4 => RowIcon::Message,
                        _ => RowIcon::Nav(4),
                    };
                    let show_dot = index == 6 && has_update_dot;
                    let loc = crate::ui::i18n::active_locale(ui.ctx());
                    let cat_label =
                        crate::ui::i18n::localized_category_title(loc, index, category.title);
                    if sidebar_nav_item(ui, pal, cat_label, icon, selected, show_dot) {
                        if index == 5 {
                            self.navigate_overview();
                        } else {
                            self.navigate_to(category.legacy_page, None);
                        }
                    }
                    if index == 5 {
                        sidebar_group_divider(ui, pal);
                    }
                }
            });
    }

    fn render_directory_page(
        &mut self,
        ui: &mut egui::Ui,
        pal: &SettingsPalette,
        data: &mut SettingsContent<'_>,
        alerts: &[SettingsAlert],
    ) {
        ui.set_max_width(ui.available_width().min(720.0));
        let detail = self.detail();
        let category_index = category_for(self.active_tab, detail);
        let category = &CATEGORIES[category_index];
        let query = self.search_query.trim().to_lowercase();
        let searching = !query.is_empty();
        if searching {
            self.office_colors.close();
        }
        let showing_overview = !searching && detail.is_none() && category_index == 5;
        let loc = crate::ui::i18n::active_locale(ui.ctx());

        if searching || detail.is_some() || !self.directory_history.is_empty() {
            let back = if searching {
                crate::ui::i18n::tr(loc, crate::ui::i18n::TextKey::SettingsBack)
            } else if self
                .directory_history
                .last()
                .is_some_and(|origin| !origin.query.is_empty())
            {
                crate::ui::i18n::tr(loc, crate::ui::i18n::TextKey::SettingsBackSearch)
            } else if self
                .directory_history
                .last()
                .is_some_and(|origin| origin.detail.is_some())
            {
                crate::ui::i18n::tr(loc, crate::ui::i18n::TextKey::SettingsBackPrev)
            } else if self
                .directory_history
                .last()
                .is_some_and(|origin| origin.on_overview)
            {
                crate::ui::i18n::tr(loc, crate::ui::i18n::TextKey::SettingsBackOverview)
            } else {
                ""
            };
            let fallback_label;
            let back = if back.is_empty() {
                let target_cat_title = self
                    .directory_history
                    .last()
                    .map(|origin| {
                        CATEGORIES[category_for(origin.page, origin.detail)].title_for(loc)
                    })
                    .unwrap_or_else(|| category.title_for(loc));
                fallback_label = format!("‹ {target_cat_title}");
                &fallback_label
            } else {
                back
            };
            if themed_chip_button(ui, back, false, pal).clicked() {
                self.directory_back(ui.ctx());
                return;
            }
            ui.add_space(8.0);
        }

        let title = if searching {
            crate::ui::i18n::l_loc(loc, "搜索结果", "Search Results")
        } else if let Some(group) = detail {
            group.title_for(loc)
        } else if showing_overview {
            crate::ui::i18n::l_loc(loc, "概览与外观", "Overview & Look")
        } else {
            category.title_for(loc)
        };
        if showing_overview {
            let header_w = ui.available_width().max(120.0);
            let opts = [
                (
                    SettingsTheme::CreamLight,
                    crate::ui::i18n::l_loc(loc, "浅色", "Light"),
                ),
                (
                    SettingsTheme::MochaDark,
                    crate::ui::i18n::l_loc(loc, "深色", "Dark"),
                ),
                (
                    SettingsTheme::System,
                    crate::ui::i18n::l_loc(loc, "跟随系统", "Auto"),
                ),
            ];
            let header_rect = if header_w >= 340.0 {
                ui.allocate_ui_with_layout(
                    Vec2::new(header_w, 34.0),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ui.set_max_width(header_w);
                        ui.label(
                            egui::RichText::new(title)
                                .font(sfont(TypeRole::Title1))
                                .color(pal.text),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            if segmented_control(
                                ui,
                                &mut data.settings.settings_theme,
                                &opts,
                                46.0,
                                pal,
                            ) {
                                data.flags.settings_changed = true;
                            }
                            if header_w >= 430.0 {
                                ui.label(
                                    egui::RichText::new(crate::ui::i18n::l_loc(
                                        loc,
                                        "设置窗口",
                                        "Window",
                                    ))
                                    .font(sfont_w(TypeRole::Callout, Weight::Medium))
                                    .color(pal.muted),
                                );
                            }
                        });
                    },
                )
                .response
                .rect
            } else {
                ui.scope(|ui| {
                    ui.label(
                        egui::RichText::new(title)
                            .font(sfont(TypeRole::Title1))
                            .color(pal.text),
                    );
                    ui.add_space(4.0);
                    if segmented_control(ui, &mut data.settings.settings_theme, &opts, 44.0, pal) {
                        data.flags.settings_changed = true;
                    }
                })
                .response
                .rect
            };
            let (hl, scroll) = self.locate_effect_for(SettingGroup::WindowTheme);
            super::widgets::v3_apply_locate_effect(
                ui,
                header_rect,
                hl,
                scroll,
                data.settings.paw_reduce_motion,
                pal,
            );
        } else {
            let heading = ui.add(
                egui::Label::new(
                    egui::RichText::new(title)
                        .font(sfont(TypeRole::Title1))
                        .color(pal.text),
                )
                .wrap(),
            );
            if let Some(group) = detail.filter(|_| !searching) {
                ui.interact(
                    heading.rect,
                    egui::Id::new(("settings_detail_title", group)),
                    Sense::focusable_noninteractive(),
                )
                .widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, title));
            }
        }

        // Keep the form's input IDs stable when feedback appears or expires.
        ui.push_id("settings_feedback", |ui| {
            self.render_settings_feedback(ui, pal)
        });
        if !searching && detail.is_none() && !showing_overview {
            ui.add(
                egui::Label::new(
                    egui::RichText::new(category.description_for(loc))
                        .font(sfont(TypeRole::Callout))
                        .color(pal.muted),
                )
                .wrap(),
            );
        }
        ui.add_space(if showing_overview { 10.0 } else { 14.0 });

        let mut scroll = egui::ScrollArea::vertical()
            .id_salt((
                "settings_content",
                searching,
                showing_overview,
                category_index,
                detail,
            ))
            .drag_to_scroll(false)
            .animated(!data.settings.paw_reduce_motion && self.pending_locate.is_none())
            .auto_shrink([false, false]);
        if let Some(offset) = self.restore_scroll.take() {
            scroll = scroll.vertical_scroll_offset(offset);
        }
        let out = scroll.show(ui, |ui| {
            if let Some(opened) = self.directory_opened_at {
                let progress = (opened.elapsed().as_secs_f32() / 0.16).min(1.0);
                if !searching && !data.settings.paw_reduce_motion && progress < 1.0 {
                    ui.multiply_opacity(0.70 + 0.30 * progress);
                    ui.ctx()
                        .request_repaint_after(std::time::Duration::from_millis(16));
                } else {
                    self.directory_opened_at = None;
                }
            }
            if searching {
                self.render_directory_results(ui, pal, &query);
            } else if showing_overview {
                self.render_overview(ui, pal, data, alerts);
            } else {
                self.render_category_level1(ui, pal, category_index, data);
                if let Some((_, started, _)) = self.pending_locate {
                    let rem = std::time::Duration::from_millis(1200)
                        .saturating_sub(started.elapsed());
                    if rem.is_zero() {
                        self.pending_locate = None;
                    } else if data.settings.paw_reduce_motion {
                        ui.ctx().request_repaint_after(rem);
                    } else {
                        ui.ctx()
                            .request_repaint_after(std::time::Duration::from_millis(16));
                    }
                }
            }
            ui.add_space(8.0);
        });
        self.directory_scroll = out.state.offset.y;
    }

    fn render_directory_results(&mut self, ui: &mut egui::Ui, pal: &SettingsPalette, query: &str) {
        let matches = search_settings(query);
        if matches.is_empty() {
            settings_card(ui, pal, "没有找到相关设置", None, |ui| {
                ui.label("试试搜「耳机」「喝水」「百宝袋」或「开机」。");
            });
            return;
        }
        if std::mem::take(&mut self.search_submit) {
            self.open_setting_detail(
                matches[0],
                Some(egui::Id::new("peeko_settings_search_input")),
            );
            ui.ctx().request_repaint();
            return;
        }
        let loc = crate::ui::i18n::active_locale(ui.ctx());
        let mut selected = None;
        v2_card_frame(ui, pal, |ui| {
            for (index, &group) in matches.iter().enumerate() {
                if index > 0 {
                    v2_row_divider(ui, pal);
                }
                let cat_title =
                    CATEGORIES[category_for(page_for(group), Some(group))].title_for(loc);
                let label = if group == SettingGroup::PetDisplay
                    && super::office_colors::is_color_query(query)
                {
                    crate::ui::i18n::l_loc(loc, "键盘和鼠标配色", "Keyboard & Mouse Colors")
                } else {
                    group.title_for(loc)
                };
                let resp = v2_nav_row(
                    ui,
                    pal,
                    ("settings_search_hit", group),
                    None,
                    label,
                    cat_title,
                    None,
                );
                if resp.clicked() {
                    selected = Some((group, resp.id));
                }
            }
        });
        if let Some((group, focus)) = selected {
            self.open_setting_detail(group, Some(focus));
            ui.ctx().request_repaint();
        }
    }

    fn render_settings_feedback(&mut self, ui: &mut egui::Ui, pal: &SettingsPalette) {
        if let Some((ok, message, at)) = &self.save_feedback {
            let remaining = std::time::Duration::from_secs(3).saturating_sub(at.elapsed());
            if !ok || !remaining.is_zero() {
                if *ok {
                    ui.ctx().request_repaint_after(remaining);
                }
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(message)
                            .font(sfont_w(TypeRole::Footnote, Weight::Medium))
                            .color(if *ok { pal.sage } else { pal.coral }),
                    )
                    .wrap(),
                );
            }
        }
    }
}

fn sidebar_group_divider(ui: &mut egui::Ui, pal: &SettingsPalette) {
    let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 11.0), Sense::hover());
    ui.painter().hline(
        (r.left() + 6.0)..=(r.right() - 6.0),
        r.center().y,
        Stroke::new(1.0_f32, pal.divider),
    );
}

fn sidebar_nav_item(
    ui: &mut egui::Ui,
    pal: &SettingsPalette,
    title: &str,
    icon: RowIcon,
    selected: bool,
    show_dot: bool,
) -> bool {
    let (rect, response) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), 36.0), Sense::click());
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, selected, title)
    });
    let painter = ui.painter();
    if selected || response.hovered() {
        painter.rect_filled(
            rect,
            8.0,
            if selected {
                pal.caramel_soft
            } else {
                pal.nav_hover
            },
        );
    }
    if response.has_focus() {
        painter.rect_stroke(
            rect,
            8.0,
            Stroke::new(2.0_f32, pal.caramel),
            StrokeKind::Inside,
        );
    }
    let ink = if selected { pal.caramel } else { pal.text };
    paint_row_icon(painter, icon, Pos2::new(rect.left() + 16.0, rect.center().y), 15.0, ink);
    painter.text(
        Pos2::new(rect.left() + 31.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        title,
        sfont_w(
            TypeRole::Body,
            if selected {
                Weight::Medium
            } else {
                Weight::Regular
            },
        ),
        ink,
    );
    if show_dot {
        painter.circle_filled(
            Pos2::new(rect.right() - 14.0, rect.center().y),
            3.8,
            pal.coral,
        );
    }
    response.clicked()
}

#[cfg(test)]
mod tests;
