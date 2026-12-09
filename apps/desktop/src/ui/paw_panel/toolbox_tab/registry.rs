//! 零开销静态小工具模块注册表（[`ToolboxToolModule`] trait 与静态分发入口）。
//!
//! 后续新增第 7/8 款内置小工具只需实现本 trait 并在 [`handler`] 中登记一条静态引用，
//! 无需修改 `workbench.rs`、`sizing.rs`、`top.rs`、`launcher.rs` 或 `plugin_mgr.rs`。

use super::super::*;
use super::anniversary::AnniversaryTool;
use super::capsule::CapsuleToolboxPill;
use super::muyu::MuyuTool;
use super::notes::NotesTool;
use super::salary::SalaryTool;
use super::screenshot::ScreenshotTool;
use super::stopwatch::StopwatchTool;
use super::volume::VolumeTool;
use super::window_pin::WindowPinTool;
use super::ToolboxUiState;
use crate::assist::toolbox_data::ToolboxTool;
use chrono::{DateTime, Local};
use std::time::Duration;

/// 顶栏右侧语境操作描述符（由 `workbench.rs` 统一渲染）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeaderRightAction {
    None,
    PluginManager,
    Pill {
        id: &'static str,
        label: &'static str,
        min_label: Option<&'static str>,
        selected: bool,
    },
}

/// 一级启动器 App 图标右上角实时状态角标。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum LauncherBadge {
    None,
    Dot(Color32),
    Count(usize),
}

/// 单款小工具的自包含 UI / 生命周期 / 胶囊模块契约。
pub(super) trait ToolboxToolModule: Sync {
    fn tool(&self) -> ToolboxTool;

    fn header_title(&self, state: &ToolboxUiState) -> &'static str;

    fn header_right_action(&self, state: &ToolboxUiState) -> HeaderRightAction {
        let tool = self.tool();
        if tool.has_capsule() {
            HeaderRightAction::Pill {
                id: tool.plugin_id(),
                label: "百宝袋显示",
                min_label: None,
                selected: state.is_pinned_in_capsule(tool),
            }
        } else {
            HeaderRightAction::None
        }
    }

    fn on_header_right_click(&self, state: &mut ToolboxUiState) {
        let tool = self.tool();
        if tool.has_capsule() {
            state.toggle_pinned_in_capsule(tool);
        }
    }

    fn has_active_submode(&self, _state: &ToolboxUiState) -> bool {
        false
    }

    fn step_back(&self, _state: &mut ToolboxUiState) -> bool {
        false
    }

    fn on_leave(&self, _state: &mut ToolboxUiState) {}

    fn on_uninstall(&self, _state: &mut ToolboxUiState) {}

    fn launcher_badge(&self, _state: &ToolboxUiState, _settings: &Settings) -> LauncherBadge {
        LauncherBadge::None
    }

    fn launcher_caption(&self, _state: &ToolboxUiState) -> Option<String> {
        None
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_app_icon(
        &self,
        painter: &egui::Painter,
        rect: Rect,
        skin: &DesktopSkinPalette,
        hovered: bool,
        dimmed: bool,
        s: f32,
    );

    #[allow(clippy::too_many_arguments)]
    fn render_body(
        &self,
        state: &mut ToolboxUiState,
        ui: &mut egui::Ui,
        body: &PawPanelBodyData<'_>,
        accent: Color32,
        skin: &DesktopSkinPalette,
        s: f32,
        out: &mut PawFrameOutput,
    ) -> bool;

    fn next_repaint_wait(
        &self,
        _state: &mut ToolboxUiState,
        _body: &PawPanelBodyData<'_>,
    ) -> Option<Duration> {
        None
    }

    /// 折叠态百宝袋胶囊多药丸排布顺序（值越小越靠左）。
    fn capsule_priority(&self) -> u8 {
        100
    }

    fn capsule_pill(
        &self,
        _state: &ToolboxUiState,
        _now: DateTime<Local>,
    ) -> Option<CapsuleToolboxPill> {
        None
    }

    fn paint_capsule_glyph(
        &self,
        _painter: &egui::Painter,
        _center: Pos2,
        _size: f32,
        _color: Color32,
        _s: f32,
    ) {
    }

    fn collapsed_capsule_tick_wait(
        &self,
        _state: &ToolboxUiState,
        _now: DateTime<Local>,
    ) -> Option<Duration> {
        None
    }
}

static VOLUME_TOOL: VolumeTool = VolumeTool;
static STOPWATCH_TOOL: StopwatchTool = StopwatchTool;
static NOTES_TOOL: NotesTool = NotesTool;
static ANNIVERSARY_TOOL: AnniversaryTool = AnniversaryTool;
static SALARY_TOOL: SalaryTool = SalaryTool;
static MUYU_TOOL: MuyuTool = MuyuTool;
static SCREENSHOT_TOOL: ScreenshotTool = ScreenshotTool;
static WINDOW_PIN_TOOL: WindowPinTool = WindowPinTool;

pub(super) fn handler(tool: ToolboxTool) -> &'static dyn ToolboxToolModule {
    match tool {
        ToolboxTool::Volume => &VOLUME_TOOL,
        ToolboxTool::Stopwatch => &STOPWATCH_TOOL,
        ToolboxTool::Notes => &NOTES_TOOL,
        ToolboxTool::Anniversary => &ANNIVERSARY_TOOL,
        ToolboxTool::Salary => &SALARY_TOOL,
        ToolboxTool::Muyu => &MUYU_TOOL,
        ToolboxTool::Screenshot => &SCREENSHOT_TOOL,
        ToolboxTool::WindowPin => &WINDOW_PIN_TOOL,
    }
}
