//! 旧版配置迁移、数据目录重映射与数值边界归一化。

use super::settings::{default_notice_api_port, default_paw_panel_width_pt};
use super::{PawTab, Settings, SETTINGS_SCHEMA_VERSION};

impl Settings {
    /// 当用户数据目录由 `%APPDATA%\Peeko` 迁移至 `%APPDATA%\Pawkit` 后，
    /// 自动重写仍指向旧目录的角色包、歌词目录与本地日历路径，确保升级零断链。
    pub(super) fn remap_legacy_data_paths(&mut self, active_data_dir: &std::path::Path) -> bool {
        let mut changed = false;
        for field in [
            &mut self.active_petpack_dir,
            &mut self.lyrics_local_dir,
            &mut self.calendar_local_ics_path,
            &mut self.island_sound.custom_wav_path,
        ] {
            if let Some(remapped) =
                pawkit_core::fs_util::remap_legacy_data_path(field, active_data_dir)
            {
                *field = remapped;
                changed = true;
            }
        }
        changed
    }

    /// 将共用的置顶设置拆成两项，并保留一次性歌词默认设置与全开页签升级迁移。
    pub fn migrate_legacy(&mut self) -> bool {
        let migrated_topmost = self.paw_topmost.is_none();
        self.paw_topmost.get_or_insert(self.topmost);
        let mut migrated_lyrics = false;
        if !self.lyrics_online_default_v2 {
            self.lyrics_online_default_v2 = true;
            if self.lyrics_enabled {
                self.lyrics_network_enabled = true;
                self.lyrics_show_translation = true;
            }
            migrated_lyrics = true;
        }
        let mut migrated_ai_tab = false;
        if !self.ai_quota_tab_migrated_v1 {
            self.ai_quota_tab_migrated_v1 = true;
            migrated_ai_tab = true;
            if self.paw_enabled_tabs.len() == 11
                && !self.paw_enabled_tabs.contains(&PawTab::AiQuota)
            {
                self.paw_enabled_tabs.push(PawTab::AiQuota);
            }
        }
        let mut migrated_wireless_tab = false;
        if !self.wireless_tab_migrated_v1 {
            self.wireless_tab_migrated_v1 = true;
            migrated_wireless_tab = true;
            if self.paw_enabled_tabs.len() == 12
                && !self.paw_enabled_tabs.contains(&PawTab::Wireless)
            {
                self.paw_enabled_tabs.push(PawTab::Wireless);
            }
        }
        let mut migrated_toolbox_tab = false;
        if !self.toolbox_tab_migrated_v1 {
            self.toolbox_tab_migrated_v1 = true;
            migrated_toolbox_tab = true;
            if !self.paw_enabled_tabs.contains(&PawTab::Toolbox) {
                self.paw_enabled_tabs.push(PawTab::Toolbox);
            }
        }
        let mut migrated_perf_tab = false;
        if !self.perf_tab_migrated_v1 {
            self.perf_tab_migrated_v1 = true;
            migrated_perf_tab = true;
            if self.perf_monitor_enabled && !self.paw_enabled_tabs.contains(&PawTab::Perf) {
                if let Some(tb_idx) = self.paw_enabled_tabs.iter().position(|t| *t == PawTab::Toolbox) {
                    self.paw_enabled_tabs.insert(tb_idx, PawTab::Perf);
                } else {
                    self.paw_enabled_tabs.push(PawTab::Perf);
                }
            }
        }
        let migrated_schema_v2 = self.schema_version < SETTINGS_SCHEMA_VERSION;
        if migrated_schema_v2 {
            self.schema_version = SETTINGS_SCHEMA_VERSION;
        }
        migrated_topmost
            || migrated_lyrics
            || migrated_ai_tab
            || migrated_wireless_tab
            || migrated_toolbox_tab
            || migrated_perf_tab
            || migrated_schema_v2
    }

    /// 归一化/钳制数值字段，确保旧配置或手工编辑配置不会产生越界值。
    pub fn sanitize(&mut self) {
        self.stage_scale = if self.stage_scale.is_finite() {
            let range = Self::STAGE_SCALE_RANGE;
            self.stage_scale.clamp(*range.start() as f32 / 100.0, *range.end() as f32 / 100.0)
        } else {
            Self::DEFAULT_STAGE_SCALE
        };
        self.water_goal_cups = self.water_goal_cups.clamp(1, 24);
        self.water_interval_mins = self.water_interval_mins.clamp(15, 240);
        self.sedentary_mins = self.sedentary_mins.clamp(20, 240);
        self.focus_default_mins = self.focus_default_mins.clamp(5, 120);
        self.focus_break_mins = self.focus_break_mins.clamp(1, 60);
        self.paw_top_x = if self.paw_top_x.is_finite() {
            self.paw_top_x.clamp(0.03, 0.97)
        } else {
            0.5
        };
        self.paw_side_y = if self.paw_side_y.is_finite() {
            self.paw_side_y.clamp(0.15, 0.85)
        } else {
            0.5
        };
        if self.notice_api_port < 1024 {
            self.notice_api_port = default_notice_api_port();
        }
        self.paw_free_return_mins = self.paw_free_return_mins.min(30);
        self.paw_panel_width_pt = if self.paw_panel_width_pt.is_finite() {
            self.paw_panel_width_pt.clamp(360.0, 520.0)
        } else {
            default_paw_panel_width_pt()
        };
        if let Some(pos) = self.paw_free_rel_pos {
            if pos[0].is_finite() && pos[1].is_finite() {
                self.paw_free_rel_pos = Some([pos[0].clamp(0.02, 0.98), pos[1].clamp(0.04, 0.96)]);
            } else {
                self.paw_free_rel_pos = None;
            }
        }
        let lyric_range = Self::LYRICS_OFFSET_MS_RANGE;
        self.lyrics_offset_ms = self.lyrics_offset_ms.clamp(*lyric_range.start(), *lyric_range.end());
        self.calendar_remind_mins = self.calendar_remind_mins.clamp(0, 60);
        self.ai_quota.sanitize();
        self.ai_sessions.sanitize();
        self.toolbox.sanitize();
        self.island_sound.sanitize();
        crate::assist::perf_monitor::sanitize_capsule_perf_metrics(&mut self.capsule_perf_metrics);
        self.paw_enabled_tabs = self.effective_paw_enabled_tabs();
        if !self.paw_enabled_tabs.contains(&self.paw_default_tab) {
            self.paw_default_tab = self.paw_enabled_tabs[0];
        }
        self.capsule_order = self.effective_capsule_order();
        let mut pinned_dedup = Vec::with_capacity(self.capsule_wireless_pinned.len().min(2));
        for id in &self.capsule_wireless_pinned {
            let trimmed = id.trim();
            if !trimmed.is_empty() && !pinned_dedup.iter().any(|existing| existing == trimmed) {
                pinned_dedup.push(trimmed.to_owned());
                if pinned_dedup.len() >= 2 {
                    break;
                }
            }
        }
        self.capsule_wireless_pinned = pinned_dedup;
        self.plugin_configs.retain(|k, _| !k.trim().is_empty());
        self.disabled_plugins.retain(|k| !k.trim().is_empty());
        self.enabled_external_plugins
            .retain(|k| !k.trim().is_empty());
        self.custom_theme_pack_id = self
            .custom_theme_pack_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        self.desktop_skin_opacity_pct = self.desktop_skin_opacity_pct.map(|v| v.clamp(45, 100));
        self.ignored_update_version = self
            .ignored_update_version
            .trim()
            .trim_start_matches(['v', 'V'])
            .to_owned();
    }
}
