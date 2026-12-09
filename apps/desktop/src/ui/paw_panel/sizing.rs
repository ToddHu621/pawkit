//! 百宝袋面板、悬浮视口与音乐简栏的自适应逻辑尺寸测算。

use super::*;

pub(super) const STANDARD_PANEL_HEIGHT: f32 = 168.0;

fn unified_panel_width(base: f32, stage_scale: f32) -> f32 {
    let scale = stage_ui_scale(stage_scale).min(1.08);
    (base.clamp(360.0, 520.0) * scale).clamp(360.0, 540.0)
}

impl PawPanelState {
    pub(super) fn panel_measure_layout_key(
        settings: &Settings,
        has_multi_pages: bool,
    ) -> (u16, u16, bool) {
        let d_s = stage_ui_scale(settings.stage_scale).min(1.08);
        let unified_w = unified_panel_width(settings.paw_panel_width_pt, settings.stage_scale);
        (
            unified_w.round() as u16,
            (d_s * 100.0).round() as u16,
            has_multi_pages,
        )
    }

    pub(super) fn tab_size_substate(
        &self,
        settings: &Settings,
        has_media: bool,
        item_count_bucket: usize,
    ) -> u16 {
        let low = match self.active_tab {
            PawTab::Music => {
                let lyrics_open = settings.lyrics_enabled && self.is_music_lyrics_expanded();
                u8::from(has_media)
                    | (u8::from(lyrics_open) << 1)
                    | (u8::from(self.music_volume_open) << 2)
            }
            PawTab::Todo => {
                u8::from(self.todo_time_open)
                    | (u8::from(matches!(self.todo_composer, TodoComposer::Edit { .. })) << 1)
            }
            PawTab::Water => u8::from(self.water_beads_view),
            PawTab::Weather => {
                u8::from(settings.weather_enabled) | (u8::from(self.weather_solar_open) << 1)
            }
            PawTab::Calendar => {
                u8::from(settings.calendar_enabled)
                    | (u8::from(self.calendar_composer_open) << 1)
                    | (u8::from(self.calendar_show_ended) << 2)
            }
            PawTab::Clipboard => u8::from(settings.safe_clipboard_enabled),
            PawTab::Shelf => u8::from(self.shelf_tab.has_undo()),
            PawTab::Mail => {
                u8::from(settings.mail_otp.enabled)
                    | (u8::from(!settings.mail_otp.email.trim().is_empty()) << 1)
            }
            PawTab::AiQuota => {
                u8::from(super::ai_quota_is_active(settings))
                    | (u8::from(!settings.ai_quota.enabled_accounts().is_empty()) << 1)
                    | (u8::from(super::ai_sessions_is_active(settings)) << 2)
                    | ((self.effective_ai_subtab(settings) as u8) << 3)
            }
            PawTab::Wireless => u8::from(self.wireless_focus_id.is_some()),
            PawTab::Stock => {
                let sub = match &self.stock_state.subview {
                    stock_tab::StockSubview::Home => 0u8,
                    stock_tab::StockSubview::Add => 1u8,
                    stock_tab::StockSubview::Detail(_) => 2u8,
                };
                u8::from(settings.stock_watch.enabled) | (sub << 1)
            }
            PawTab::Perf => u8::from(
                settings.perf_monitor_enabled
                    && !settings.disabled_plugins.contains("perf-monitor"),
            ),
            PawTab::Toolbox => self.toolbox_state.size_substate_low_byte(),
            _ => 0,
        };
        u16::from(low) | ((item_count_bucket.min(15) as u16) << 8)
    }

    /// 计算悬浮百宝袋视口（`TopFixed` / `FreeStay`）在收起与展开态所需的无抖动透明容器尺寸。
    pub fn desired_floating_viewport_pt(
        &self,
        is_top_capsule: bool,
        capsule_morph: f32,
    ) -> Vec2 {
        if is_top_capsule {
            let full_w = 456.0;
            let mut w = if self.open {
                full_w
            } else {
                58.0 + (full_w - 58.0) * capsule_morph.clamp(0.0, 1.0)
            };
            let mut h = 44.0 + 8.0 * (1.0 - capsule_morph.clamp(0.0, 1.0));
            if self.notice_popover_open && !self.open {
                w = w.max(340.0);
                h = h.max(232.0);
            }
            if self.show_context_menu {
                w = w.max(168.0);
                h = h.max(182.0);
            }
            Vec2::new(w, h)
        } else {
            let mut w: f32 = 58.0;
            let mut h: f32 = 54.0;
            if self.notice_popover_open && !self.open {
                w = w.max(340.0);
                h = h.max(232.0);
            }
            if self.show_context_menu {
                w = w.max(168.0);
                h = h.max(198.0);
            }
            Vec2::new(w, h)
        }
    }

    /// 返回当前展开面板的目标逻辑宽高（用于视口扩展与定位）。
    pub fn desired_panel_size_pt(&self, stage_scale: f32) -> Vec2 {
        let d_s = stage_ui_scale(stage_scale).min(1.08);
        let unified_w = unified_panel_width(420.0, stage_scale);
        if self.active_plugin_id.is_some() {
            return Vec2::new(unified_w, (200.0 + 10.0) * d_s);
        }
        let h = match self.active_tab {
            PawTab::Music
            | PawTab::Todo
            | PawTab::Focus
            | PawTab::Sedentary
            | PawTab::Shelf
            | PawTab::Clipboard
            | PawTab::Mail
            | PawTab::AiQuota
            | PawTab::Care
            | PawTab::Wireless
            | PawTab::Toolbox => STANDARD_PANEL_HEIGHT * d_s,
            PawTab::Perf => perf_tab::PERF_PANEL_HEIGHT * d_s,
            PawTab::Water => {
                if self.water_beads_view {
                    230.0 * d_s
                } else {
                    STANDARD_PANEL_HEIGHT * d_s
                }
            }
            PawTab::Weather => 233.0 * d_s,
            PawTab::Calendar => 194.0 * d_s,
            PawTab::Stock => 246.0 * d_s,
        } + 10.0 * d_s;
        Vec2::new(unified_w, h)
    }

    /// 返回上一帧测算（或按当前缩放推导）的面板逻辑宽高。
    pub fn current_panel_size_pt(&self, stage_scale: f32) -> Vec2 {
        self.current_panel_size_pt
            .unwrap_or_else(|| self.desired_panel_size_pt(stage_scale))
    }

    /// 返回当前灵动胶囊的实际动画逻辑宽度（含轻微边距），供任务栏嵌入定位使用。
    pub fn current_capsule_width_pt(&self) -> f32 {
        if self.capsule_anim_w > 1.0 {
            (self.capsule_anim_w + 10.0).clamp(90.0, 440.0)
        } else {
            150.0
        }
    }

    /// 结合当前分页与真实数据条数计算紧致贴合内容的目标逻辑宽高。
    #[allow(clippy::too_many_arguments)]
    pub fn compute_adaptive_panel_size_pt(
        &self,
        settings: &Settings,
        daily: &DailyState,
        now: DateTime<Local>,
        pomo: Pomodoro,
        weather: &WeatherPairSnapshot,
        clip_svc: &SafeClipboardService,
        recent_otps: &[OtpDelivery],
        media: Option<&MediaSnapshot>,
        lyrics: Option<&LyricsSnapshot>,
        calendar: Option<&CalendarSnapshot>,
    ) -> Vec2 {
        self.compute_adaptive_panel_size_for_bag_pt(
            settings,
            daily,
            now,
            pomo,
            weather,
            clip_svc,
            recent_otps,
            media,
            lyrics,
            calendar,
            0,
        )
    }

    pub(super) fn item_count_bucket_for_tab(
        &self,
        settings: &Settings,
        daily: &DailyState,
        today_date: chrono::NaiveDate,
        clip_svc: &SafeClipboardService,
        recent_otps: &[OtpDelivery],
    ) -> usize {
        match self.active_tab {
            PawTab::Todo => daily
                .todos
                .iter()
                .filter(|t| t.scheduled_on(today_date))
                .count()
                .min(8),
            PawTab::Shelf => daily.shelf_files.len().min(6),
            PawTab::Clipboard => {
                if !settings.safe_clipboard_enabled {
                    0
                } else {
                    clip_svc
                        .lock()
                        .items
                        .iter()
                        .filter(|entry| self.clipboard_tab.filter.matches(entry))
                        .count()
                        .min(6)
                }
            }
            PawTab::Mail => {
                if !settings.mail_otp.enabled {
                    0
                } else {
                    recent_otps.len().min(5)
                }
            }
            PawTab::Care => settings.care_tasks.iter().filter(|t| t.enabled).count().min(6),
            PawTab::Stock => {
                if !settings.stock_watch.enabled {
                    0
                } else {
                    settings.stock_watch.watchlist.len().min(8)
                }
            }
            _ => 0,
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn compute_adaptive_panel_size_for_bag_pt(
        &self,
        settings: &Settings,
        daily: &DailyState,
        now: DateTime<Local>,
        _pomo: Pomodoro,
        weather: &WeatherPairSnapshot,
        clip_svc: &SafeClipboardService,
        recent_otps: &[OtpDelivery],
        media: Option<&MediaSnapshot>,
        _lyrics: Option<&LyricsSnapshot>,
        _calendar: Option<&CalendarSnapshot>,
        bag_items_count: usize,
    ) -> Vec2 {
        let d_s = stage_ui_scale(settings.stage_scale).min(1.08);
        let unified_w = unified_panel_width(settings.paw_panel_width_pt, settings.stage_scale);
        if settings.paw_treasure_bag_events && self.reminders_page_open {
            let shown = bag_items_count.clamp(1, 5) as f32;
            return Vec2::new(unified_w, ((52.0 + 48.0 * shown).clamp(136.0, 260.0) * d_s).min(312.0));
        }

        let enabled_tabs = settings.effective_paw_enabled_tabs();
        let temp_for_vp = self
            .temp_unlisted_tab
            .or_else(|| self.opened_from_strip.then_some(PawTab::Music));
        let total_pages = build_visual_pages(&enabled_tabs, temp_for_vp, self.active_tab).len()
            + self.plugin_panels.len();
        let dock_extra = if !self.reminders_page_open && total_pages > 1 {
            10.0
        } else {
            0.0
        };

        if let Some(plugin_id) = self.active_plugin_id.as_deref() {
            let node_count = self
                .plugin_panels
                .iter()
                .find(|p| p.plugin_id == plugin_id)
                .map_or(0, |p| p.tree.nodes.len());
            let target_h = (84.0 + node_count as f32 * 30.0 + dock_extra).clamp(156.0, 260.0);
            return Vec2::new(unified_w, (target_h * d_s).min(320.0 * d_s));
        }

        let w = unified_w;

        let today_date = now.date_naive();
        let media = music_tab::media_with_track_title(media);
        let music_lyrics_open = settings.lyrics_enabled && self.is_music_lyrics_expanded();
        let item_bucket =
            self.item_count_bucket_for_tab(settings, daily, today_date, clip_svc, recent_otps);

        let target_h = match self.active_tab {
            PawTab::Music => {
                if let Some(m) = media {
                    if music_lyrics_open {
                        let has_trans = _lyrics
                            .filter(|l| l.matches_media(Some(m)) && l.show_translation)
                            .and_then(|l| l.active_line(Some(m)))
                            .and_then(|line| line.translation.as_deref())
                            .is_some_and(|t| !t.trim().is_empty());
                        let trans_extra = if has_trans { 16.0 } else { 0.0 };
                        let vol_extra = if self.music_volume_open { 26.0 } else { 0.0 };
                        211.0 + trans_extra + vol_extra
                    } else if self.music_volume_open {
                        192.0
                    } else {
                        STANDARD_PANEL_HEIGHT
                    }
                } else {
                    STANDARD_PANEL_HEIGHT
                }
            }
            PawTab::Focus => STANDARD_PANEL_HEIGHT,
            PawTab::Water => {
                if self.water_beads_view {
                    230.0
                } else {
                    STANDARD_PANEL_HEIGHT
                }
            }
            PawTab::Sedentary => STANDARD_PANEL_HEIGHT,
            PawTab::Todo => self.todo_panel_height(item_bucket),
            PawTab::Shelf => {
                if item_bucket == 0 && !self.shelf_tab.has_undo() {
                    super::shelf_tab::SHELF_EMPTY_HEIGHT
                } else {
                    super::shelf_tab::SHELF_GALLERY_HEIGHT
                }
            }
            PawTab::Clipboard => STANDARD_PANEL_HEIGHT,
            PawTab::Mail => STANDARD_PANEL_HEIGHT,
            PawTab::AiQuota => STANDARD_PANEL_HEIGHT,
            PawTab::Calendar => 194.0,
            PawTab::Weather => {
                let has_weather = settings.weather_enabled
                    && (weather.office.is_some() || weather.home.is_some());
                if !has_weather {
                    STANDARD_PANEL_HEIGHT
                } else if self.weather_solar_open {
                    230.0
                } else {
                    233.0
                }
            }
            PawTab::Care => STANDARD_PANEL_HEIGHT,
            PawTab::Wireless => STANDARD_PANEL_HEIGHT,
            PawTab::Stock => {
                if !settings.stock_watch.enabled {
                    STANDARD_PANEL_HEIGHT
                } else {
                    246.0
                }
            }
            PawTab::Perf => {
                if !settings.perf_monitor_enabled
                    || settings.disabled_plugins.contains("perf-monitor")
                {
                    STANDARD_PANEL_HEIGHT
                } else {
                    perf_tab::PERF_PANEL_HEIGHT
                }
            }
            PawTab::Toolbox => STANDARD_PANEL_HEIGHT,
        };

        let target_h = target_h + dock_extra;
        let expected_substate = self.tab_size_substate(settings, media.is_some(), item_bucket);
        let layout_key = Self::panel_measure_layout_key(
            settings,
            !self.reminders_page_open && total_pages > 1,
        );
        let cached_h = if self.measured_panel_layout_key == Some(layout_key) {
            self.measured_tab_panel_h_cache
                .get(&(self.active_tab, expected_substate))
                .copied()
        } else {
            None
        };
        let preferred_h = cached_h.map_or(target_h, |measured_h| target_h.max(measured_h));
        let max_h = (320.0 * d_s).min(346.0);
        let min_h = 132.0 * d_s;
        let h = (preferred_h * d_s).clamp(min_h, max_h.max(min_h));
        Vec2::new(w, h)
    }

    /// 返回当前精简音乐栏的目标逻辑宽高（用于视口扩展与定位）。
    pub fn desired_music_bar_size_pt(&self, stage_scale: f32, mode: PawMusicBarMode) -> Vec2 {
        let s = stage_ui_scale(stage_scale).min(1.12);
        match mode {
            PawMusicBarMode::Hidden => Vec2::ZERO,
            PawMusicBarMode::SingleLineLyric => Vec2::new(178.0 * s, 25.0 * s),
            PawMusicBarMode::LyricOrTitle => Vec2::new(204.0 * s, 29.0 * s),
        }
    }
}
