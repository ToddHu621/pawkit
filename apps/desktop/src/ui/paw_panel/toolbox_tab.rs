//! 百宝袋「小工具箱」专属分页（`PawTab::Toolbox`）薄路由：
//! 通过静态 [`ToolboxToolModule`] 注册表将一级 4 列柔彩启动器、极简滑动开关插件管理、
//! 7 款内置小工具界面与顶部胶囊状态药丸解耦至 `toolbox_tab/*` 子模块。

use super::*;
use crate::assist::audio_mixer::AudioMixerSnapshot;
use crate::assist::toolbox_data::{StopwatchState, ToolboxStore, ToolboxTool};
use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::{Duration, Instant};

mod anniversary;
pub(super) mod capsule;
mod icons;
mod ios_ui;
mod launcher;
mod muyu;
mod muyu_artwork;
mod notes;
mod plugin_mgr;
mod registry;
mod salary;
mod salary_settings;
mod screenshot;
mod stopwatch;
#[cfg(test)]
mod tests;
mod volume;
mod volume_rules;
mod window_pin;

pub use anniversary::AnniversaryDraft;
pub use registry::HeaderRightAction;

use ios_ui::own_panel_wheel_in_rect;
use muyu::MuyuFloatParticle;
use salary_settings::SalaryDraft;

/// 百宝袋「小工具」分页导航视图：一级 4 列柔彩桌面网格 -> 点击进入二级小工具页 / 插件管理页。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ToolboxSubview {
    /// 一级页：以舒展 4 列柔彩圆角卡片网格（两行四列）展示当前已安装的小工具插件。
    #[default]
    Launcher,
    /// 二级页：进入某款已安装小工具的独立界面。
    Tool(ToolboxTool),
    /// 二级页：小工具插件管理（极简双列开关卡片）。
    ManagePlugins,
}

/// 百宝袋「小工具箱」页的 UI 运行态（挂在 `PawPanelState` 上，切页/收起均完整保留状态）。
pub struct ToolboxUiState {
    pub subview: ToolboxSubview,
    pub volume_settings_open: bool,
    pub salary_settings_open: bool,
    pub screenshot_settings_open: bool,
    pub recording_screenshot_hotkey: bool,
    pub screenshot_hotkey_conflict: Option<String>,
    pub window_pin_settings_open: bool,
    pub recording_window_pin_hotkey: bool,
    pub window_pin_hotkey_conflict: Option<String>,
    pub window_pin_show_in_capsule: bool,
    pub window_pin_selected_hwnd: Option<isize>,
    pub window_pin_snapshot: Arc<crate::assist::window_pin::WindowPinSnapshot>,
    pub muyu_auto_enabled: bool,
    /// 天花板规则当前目标设备（`false` = 当前选中设备，`true` = 全部播放设备）。
    pub ceiling_target_all: bool,
    pub stopwatch: StopwatchState,
    pub store: ToolboxStore,
    pub store_loaded: bool,
    pub selected_note_id: Option<String>,
    pub(super) focus_note_title_once: bool,
    pub(super) focus_anniversary_title_once: bool,
    pub store_dirty_since: Option<Instant>,
    pub anniversary_composer: Option<AnniversaryDraft>,
    salary_draft: Option<SalaryDraft>,
    muyu_last_knock: Option<Instant>,
    muyu_last_auto_knock: Option<Instant>,
    muyu_particles: Vec<MuyuFloatParticle>,
    pub copy_feedback_until: Option<Instant>,
    pub copy_feedback_label: &'static str,
    pub audio_snapshot: Arc<AudioMixerSnapshot>,
}

impl Default for ToolboxUiState {
    fn default() -> Self {
        Self {
            subview: ToolboxSubview::Launcher,
            volume_settings_open: false,
            salary_settings_open: false,
            screenshot_settings_open: false,
            recording_screenshot_hotkey: false,
            screenshot_hotkey_conflict: None,
            window_pin_settings_open: false,
            recording_window_pin_hotkey: false,
            window_pin_hotkey_conflict: None,
            window_pin_show_in_capsule: true,
            window_pin_selected_hwnd: None,
            window_pin_snapshot: Arc::new(
                crate::assist::window_pin::WindowPinSnapshot::default(),
            ),
            muyu_auto_enabled: false,
            ceiling_target_all: false,
            stopwatch: StopwatchState::default(),
            store: ToolboxStore::default(),
            store_loaded: false,
            selected_note_id: None,
            focus_note_title_once: false,
            focus_anniversary_title_once: false,
            store_dirty_since: None,
            anniversary_composer: None,
            salary_draft: None,
            muyu_last_knock: None,
            muyu_last_auto_knock: None,
            muyu_particles: Vec::new(),
            copy_feedback_until: None,
            copy_feedback_label: "",
            audio_snapshot: Arc::new(AudioMixerSnapshot::default()),
        }
    }
}

impl ToolboxUiState {
    pub fn active_tool(&self) -> Option<ToolboxTool> {
        match self.subview {
            ToolboxSubview::Tool(t) => Some(t),
            ToolboxSubview::Launcher | ToolboxSubview::ManagePlugins => None,
        }
    }

    pub fn header_title(&self) -> &'static str {
        match self.subview {
            ToolboxSubview::Launcher => "小工具",
            ToolboxSubview::ManagePlugins => "插件管理",
            ToolboxSubview::Tool(tool) => registry::handler(tool).header_title(self),
        }
    }

    pub fn header_right_action(&mut self) -> HeaderRightAction {
        match self.subview {
            ToolboxSubview::Launcher => HeaderRightAction::PluginManager,
            ToolboxSubview::ManagePlugins => HeaderRightAction::None,
            ToolboxSubview::Tool(tool) => {
                if Self::supports_capsule_pin(tool)
                    && !self.store_loaded
                    && self.store == ToolboxStore::default()
                {
                    self.ensure_loaded();
                }
                registry::handler(tool).header_right_action(self)
            }
        }
    }

    pub fn on_header_right_click(&mut self) {
        match self.subview {
            ToolboxSubview::Launcher => self.open_plugin_manager(),
            ToolboxSubview::ManagePlugins => {}
            ToolboxSubview::Tool(tool) => registry::handler(tool).on_header_right_click(self),
        }
    }

    /// 供 `sizing.rs` 编码小工具页测高缓存子状态：低 4 位（0..=15）编码子视图，bit 4 编码工具内部子模式。
    pub fn size_substate_low_byte(&self) -> u8 {
        let (sub, has_submode) = match self.subview {
            ToolboxSubview::Launcher => (0u8, false),
            ToolboxSubview::ManagePlugins => (1u8, false),
            ToolboxSubview::Tool(tool) => (
                2u8.saturating_add(tool as u8),
                registry::handler(tool).has_active_submode(self),
            ),
        };
        (sub & 0x0F) | (u8::from(has_submode) << 4)
    }

    pub fn supports_capsule_pin(tool: ToolboxTool) -> bool {
        tool.has_capsule()
    }

    pub fn is_pinned_in_capsule(&self, tool: ToolboxTool) -> bool {
        match tool {
            ToolboxTool::Salary => self.store.salary.show_in_capsule,
            ToolboxTool::Stopwatch => self.store.stopwatch_show_in_capsule,
            ToolboxTool::Muyu => self.store.muyu.show_in_capsule,
            ToolboxTool::Anniversary => self.store.anniversary_show_in_capsule,
            ToolboxTool::WindowPin => self.window_pin_show_in_capsule,
            ToolboxTool::Volume | ToolboxTool::Notes | ToolboxTool::Screenshot => false,
        }
    }

    pub fn set_pinned_in_capsule(&mut self, tool: ToolboxTool, pinned: bool) {
        if !Self::supports_capsule_pin(tool) {
            return;
        }
        if !self.store_loaded {
            if self.store == ToolboxStore::default() {
                self.ensure_loaded();
            } else {
                self.store_loaded = true;
            }
        }
        let changed = match tool {
            ToolboxTool::Salary => {
                let prev = self.store.salary.show_in_capsule;
                self.store.salary.show_in_capsule = pinned;
                prev != pinned
            }
            ToolboxTool::Stopwatch => {
                let prev = self.store.stopwatch_show_in_capsule;
                self.store.stopwatch_show_in_capsule = pinned;
                prev != pinned
            }
            ToolboxTool::Muyu => {
                let prev = self.store.muyu.show_in_capsule;
                self.store.muyu.show_in_capsule = pinned;
                prev != pinned
            }
            ToolboxTool::Anniversary => {
                let prev = self.store.anniversary_show_in_capsule;
                self.store.anniversary_show_in_capsule = pinned;
                prev != pinned
            }
            ToolboxTool::WindowPin => {
                let prev = self.window_pin_show_in_capsule;
                self.window_pin_show_in_capsule = pinned;
                prev != pinned
            }
            ToolboxTool::Volume | ToolboxTool::Notes | ToolboxTool::Screenshot => false,
        };
        if changed {
            self.mark_dirty_now(true);
        }
    }

    pub fn toggle_pinned_in_capsule(&mut self, tool: ToolboxTool) -> bool {
        if !Self::supports_capsule_pin(tool) {
            return false;
        }
        if !self.store_loaded {
            if self.store == ToolboxStore::default() {
                self.ensure_loaded();
            } else {
                self.store_loaded = true;
            }
        }
        let next = !self.is_pinned_in_capsule(tool);
        self.set_pinned_in_capsule(tool, next);
        next
    }

    fn reset_transient_submodes(&mut self) {
        for tool in ToolboxTool::ALL {
            registry::handler(tool).on_leave(self);
        }
    }

    pub fn open_tool(&mut self, tool: ToolboxTool) {
        self.reset_transient_submodes();
        self.subview = ToolboxSubview::Tool(tool);
    }

    pub fn open_plugin_manager(&mut self) {
        self.reset_transient_submodes();
        self.subview = ToolboxSubview::ManagePlugins;
    }

    pub fn return_launcher(&mut self) {
        self.reset_transient_submodes();
        self.subview = ToolboxSubview::Launcher;
    }

    /// 逐层返回上一级（工具内部子模式 -> 工具主页 -> App 桌面；插件管理 -> App 桌面）。
    pub fn step_back(&mut self) -> bool {
        match self.subview {
            ToolboxSubview::Launcher => false,
            ToolboxSubview::ManagePlugins => {
                self.return_launcher();
                true
            }
            ToolboxSubview::Tool(tool) => {
                if registry::handler(tool).step_back(self) {
                    true
                } else {
                    self.return_launcher();
                    true
                }
            }
        }
    }

    /// 若当前正打开的小工具插件已被移除，自动平滑退回一级 App 图标网格，并通知各已卸载模块清理后台态。
    pub fn ensure_subview_installed(&mut self, disabled_plugins: &BTreeSet<String>) {
        for tool in ToolboxTool::ALL {
            if !tool.is_installed(disabled_plugins) {
                registry::handler(tool).on_uninstall(self);
            }
        }
        if let ToolboxSubview::Tool(tool) = self.subview {
            if !tool.is_installed(disabled_plugins) {
                self.return_launcher();
            }
        }
    }

    pub fn ensure_loaded(&mut self) {
        if !self.store_loaded {
            self.store_loaded = true;
            if !cfg!(test) {
                self.store = ToolboxStore::load();
            }
            if self.selected_note_id.is_none() {
                if let Some(&first_idx) = self.store.sorted_note_indices().first() {
                    self.selected_note_id = Some(self.store.notes[first_idx].id.clone());
                }
            }
        }
    }

    pub fn flush_if_dirty(&mut self, force: bool) {
        let should_save = self
            .store_dirty_since
            .is_some_and(|since| force || since.elapsed() >= Duration::from_millis(500));
        if should_save {
            self.store_dirty_since = None;
            if !cfg!(test) {
                let _ = self.store.save();
            }
        }
    }

    pub(super) fn mark_dirty_now(&mut self, immediate: bool) {
        if immediate {
            self.store_dirty_since = None;
            if !cfg!(test) {
                let _ = self.store.save();
            }
        } else {
            self.store_dirty_since = Some(Instant::now());
        }
    }

    pub(super) fn trigger_copy_feedback(&mut self, label: &'static str) {
        self.copy_feedback_label = label;
        self.copy_feedback_until = Some(Instant::now() + Duration::from_millis(1200));
    }

    pub(super) fn active_copy_feedback(&self) -> Option<&'static str> {
        self.copy_feedback_until
            .filter(|&until| Instant::now() < until)
            .map(|_| self.copy_feedback_label)
    }
}

impl PawPanelState {
    pub fn set_audio_mixer_snapshot(&mut self, snap: Arc<AudioMixerSnapshot>) {
        self.toolbox_state.audio_snapshot = snap;
    }

    pub fn set_window_pin_snapshot(
        &mut self,
        snap: Arc<crate::assist::window_pin::WindowPinSnapshot>,
    ) {
        self.toolbox_state.window_pin_snapshot = snap;
    }

    pub(super) fn render_tab_toolbox(
        &mut self,
        ui: &mut egui::Ui,
        body: &PawPanelBodyData<'_>,
        out: &mut PawFrameOutput,
    ) -> bool {
        self.toolbox_state.ensure_loaded();
        self.toolbox_state.flush_if_dirty(false);
        self.toolbox_state
            .ensure_subview_installed(&body.settings.disabled_plugins);

        let s = active_drawer_scale(ui.ctx());
        let skin = active_desktop_skin(ui.ctx());
        let dom = crate::ui::island_paint::page_domain_colors(PawTab::Toolbox, &skin);
        let accent = dom.accent;
        let mut editing_text = false;

        ui.spacing_mut().item_spacing.y = 0.0;

        // 二级页面按 Esc 逐层返回上一级（输入框聚焦或 IME 组合时不拦截）
        let ime_active = ui.ctx().viewport(|v| v.ime_owns_keys || v.ime_composing);
        if !ime_active
            && !ui.ctx().wants_keyboard_input()
            && self.toolbox_state.subview != ToolboxSubview::Launcher
            && ui.input(|i| i.key_pressed(egui::Key::Escape))
        {
            self.toolbox_state.step_back();
        }

        match self.toolbox_state.subview {
            ToolboxSubview::Launcher => {
                launcher::render_toolbox_launcher(&mut self.toolbox_state, ui, body, accent, &skin, s);
            }
            ToolboxSubview::ManagePlugins => {
                plugin_mgr::render_toolbox_manage_plugins(ui, body, accent, &skin, s, out);
            }
            ToolboxSubview::Tool(tool) => {
                let full_body_rect = ui.available_rect_before_wrap();
                let body_h = full_body_rect.height().clamp(88.0 * s, 124.0 * s);
                let avail_w = full_body_rect.width().max(220.0 * s);
                let (content_rect, _) =
                    ui.allocate_exact_size(Vec2::new(avail_w, body_h), Sense::hover());
                own_panel_wheel_in_rect(ui, full_body_rect.union(content_rect));
                ui.allocate_new_ui(egui::UiBuilder::new().max_rect(content_rect), |ui| {
                    editing_text |= registry::handler(tool).render_body(
                        &mut self.toolbox_state,
                        ui,
                        body,
                        accent,
                        &skin,
                        s,
                        out,
                    );
                });
            }
        }

        for tool in ToolboxTool::ALL {
            if let Some(wait) =
                registry::handler(tool).next_repaint_wait(&mut self.toolbox_state, body)
            {
                ui.ctx().request_repaint_after(wait);
            }
        }

        editing_text
    }
}
