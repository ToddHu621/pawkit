//! 百宝袋展开态的页标题、日期时间与页面操作，
//! 两侧圆形翻页箭头与底部弹簧居中页码豆。

mod header;
mod header_controls;
mod pager_dock;
#[cfg(test)]
mod tests;

use super::*;
use crate::ui::settings_view::SettingsSection;

#[allow(dead_code, unused_imports)]
pub(super) use header_controls::header_gear_circle_btn;
pub(crate) use header_controls::paint_header_gear_icon;
#[allow(unused_imports)]
pub(crate) use pager_dock::{dock_active_pill_style, dock_idle_icon_ink};
#[allow(dead_code, unused_imports)]
pub(super) use pager_dock::workbench_number;
pub(super) use pager_dock::workbench_text;

/// 灵动岛展开态的独立分页，对应底部一颗页码豆。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VisualPage {
    pub representative: PawTab,
}

impl VisualPage {
    pub fn contains(&self, tab: PawTab) -> bool {
        self.representative == tab
    }

    pub fn label(&self) -> &'static str {
        match self.representative {
            PawTab::Water => "喝水",
            PawTab::Shelf => "置物架",
            tab => tab.label(),
        }
    }
}

/// 每个启用页签对应一个分页。提醒或其他入口也可以临时打开未启用的页签。
pub fn build_visual_pages(
    tabs: &[PawTab],
    temp_tab: Option<PawTab>,
    active_tab: PawTab,
) -> Vec<VisualPage> {
    visual_pages_for(tabs, temp_tab, active_tab)
        .into_iter()
        .map(|representative| VisualPage { representative })
        .collect()
}

pub fn visual_pages_for(
    tabs: &[PawTab],
    temp_tab: Option<PawTab>,
    active_tab: PawTab,
) -> Vec<PawTab> {
    let mut pages = Vec::with_capacity(tabs.len() + usize::from(temp_tab.is_some()));
    for tab in tabs.iter().copied().chain(temp_tab) {
        if !pages.contains(&tab) {
            pages.push(tab);
        }
    }
    if pages.is_empty() {
        pages.push(active_tab);
    }
    pages
}

pub fn step_visual_page(
    tabs: &[PawTab],
    temp_tab: Option<PawTab>,
    active_tab: PawTab,
    forward: bool,
) -> PawTab {
    let pages = visual_pages_for(tabs, temp_tab, active_tab);
    if pages.len() <= 1 {
        return active_tab;
    }
    let cur_idx = pages.iter().position(|&tab| tab == active_tab).unwrap_or(0);
    let next_idx = if forward {
        (cur_idx + 1) % pages.len()
    } else {
        (cur_idx + pages.len() - 1) % pages.len()
    };
    pages[next_idx]
}

pub(super) struct WorkbenchHeaderZones {
    pub controls: Vec<Rect>,
    #[allow(dead_code)]
    pub paw_orb: Rect,
    pub hovered_notice: Option<(PawBagPendingItem, Rect)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum WorkbenchPageSlot {
    Builtin(PawTab),
    Plugin { id: String, name: String },
}

impl WorkbenchPageSlot {
    fn label(&self) -> &str {
        match self {
            Self::Builtin(tab) => VisualPage {
                representative: *tab,
            }
            .label(),
            Self::Plugin { name, id } => {
                if name.trim().is_empty() {
                    id.as_str()
                } else {
                    name.as_str()
                }
            }
        }
    }
}

fn workbench_settings_command(tab: PawTab, plugin_id: Option<&str>, inbox: bool) -> StageCommand {
    if inbox {
        return StageCommand::OpenSettingsSection(SettingsSection::ReminderRouting);
    }
    if let Some(plugin_id) = plugin_id {
        return StageCommand::OpenPluginSettings(plugin_id.to_owned());
    }
    StageCommand::OpenSettingsSection(match tab {
        PawTab::Music => SettingsSection::Lyrics,
        PawTab::Todo => SettingsSection::Todos,
        PawTab::Water => SettingsSection::Hydration,
        PawTab::Focus => SettingsSection::FocusTimer,
        PawTab::Sedentary => SettingsSection::Sedentary,
        PawTab::Weather => SettingsSection::Weather,
        PawTab::Calendar => SettingsSection::Calendar,
        PawTab::Shelf => SettingsSection::Shelf,
        PawTab::Clipboard => SettingsSection::Clipboard,
        PawTab::Mail => SettingsSection::Mail,
        PawTab::AiQuota => SettingsSection::AiQuota,
        PawTab::Care => SettingsSection::PetCare,
        PawTab::Wireless => SettingsSection::Wireless,
        PawTab::Stock => SettingsSection::StockWatch,
        PawTab::Perf => SettingsSection::PerfMonitor,
        PawTab::Toolbox => SettingsSection::Plugins,
    })
}

impl PawPanelState {
    pub(super) fn effective_ai_subtab(&self, settings: &Settings) -> AiSubTab {
        if !super::ai_sessions_is_active(settings) {
            return AiSubTab::Quota;
        }
        if !self.ai_subtab_user_chosen
            && (!super::ai_quota_is_active(settings) || settings.ai_quota.accounts.is_empty())
        {
            return AiSubTab::Sessions;
        }
        self.ai_subtab
    }

    pub(super) fn workbench_page_slots(&self, enabled_tabs: &[PawTab]) -> Vec<WorkbenchPageSlot> {
        let temp_for_vp = self
            .temp_unlisted_tab
            .or_else(|| self.opened_from_strip.then_some(PawTab::Music));
        let visual_pages = build_visual_pages(enabled_tabs, temp_for_vp, self.active_tab);
        let mut slots = Vec::with_capacity(visual_pages.len() + self.plugin_panels.len());
        for vp in visual_pages {
            slots.push(WorkbenchPageSlot::Builtin(vp.representative));
        }
        for snap in &self.plugin_panels {
            slots.push(WorkbenchPageSlot::Plugin {
                id: snap.plugin_id.clone(),
                name: snap.name.clone(),
            });
        }
        slots
    }

    pub(super) fn active_workbench_slot_index(&self, slots: &[WorkbenchPageSlot]) -> usize {
        if let Some(plugin_id) = self.active_plugin_id.as_deref() {
            if let Some(idx) = slots.iter().position(|slot| {
                matches!(slot, WorkbenchPageSlot::Plugin { id, .. } if id == plugin_id)
            }) {
                return idx;
            }
        }
        slots
            .iter()
            .position(|slot| matches!(slot, WorkbenchPageSlot::Builtin(tab) if *tab == self.active_tab))
            .unwrap_or(0)
    }

    pub(super) fn select_plugin_panel(&mut self, plugin_id: String, out: &mut PawFrameOutput) {
        if self.active_plugin_id.as_deref() != Some(plugin_id.as_str()) {
            self.active_plugin_id = Some(plugin_id);
            self.clipboard_tab.reset_interaction();
            self.shelf_tab.close_menu();
            self.todo_time_open = false;
            self.measured_tab_panel_h = None;
            self.refresh_panel_size_hint_for_active_page();
            out.animating = true;
        }
    }

    pub(super) fn switch_tab(
        &mut self,
        tab: PawTab,
        enabled_tabs: &[PawTab],
        out: &mut PawFrameOutput,
    ) {
        self.select_workbench_tab(tab, out);
        if !enabled_tabs.contains(&tab) {
            self.temp_unlisted_tab = Some(tab);
        }
    }

    pub(super) fn select_workbench_slot(
        &mut self,
        slot: WorkbenchPageSlot,
        out: &mut PawFrameOutput,
    ) {
        self.arm_hover_shrink_guard();
        match slot {
            WorkbenchPageSlot::Builtin(tab) => self.select_workbench_tab(tab, out),
            WorkbenchPageSlot::Plugin { id, .. } => self.select_plugin_panel(id, out),
        }
    }

    pub(super) fn step_workbench_page(
        &mut self,
        enabled_tabs: &[PawTab],
        forward: bool,
        out: &mut PawFrameOutput,
    ) {
        let slots = self.workbench_page_slots(enabled_tabs);
        if slots.len() <= 1 {
            return;
        }
        let cur = self.active_workbench_slot_index(&slots);
        let next = if forward {
            (cur + 1) % slots.len()
        } else {
            (cur + slots.len() - 1) % slots.len()
        };
        if let Some(target) = slots.get(next).cloned() {
            self.select_workbench_slot(target, out);
        }
    }

    pub(super) fn select_workbench_tab(&mut self, tab: PawTab, out: &mut PawFrameOutput) {
        if self.active_tab != tab || self.active_plugin_id.is_some() {
            self.arm_hover_shrink_guard();
            self.active_plugin_id = None;
            self.active_tab = tab;
            self.has_opened_once = true;
            self.opened_from_strip = false;
            self.temp_unlisted_tab = None;
            self.clipboard_tab.reset_interaction();
            self.shelf_tab.close_menu();
            self.todo_time_open = false;
            self.measured_tab_panel_h = None;
            self.refresh_panel_size_hint_for_active_page();
            out.commands.push(StageCommand::SetPawTab(tab));
            out.animating = true;
        }
    }
}
