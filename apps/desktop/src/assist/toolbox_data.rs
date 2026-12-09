//! 百宝袋工具箱数据层：秒表、便签随手记、纪念日、实时每秒收入、电子敲木鱼与原子持久化。
//!
//! - 秒表（[`StopwatchState`]）：纯内存高精度计时器，支持开始/暂停、无限计次、最快/最慢高亮与剪贴板导出，收起面板不丢表；
//! - 便签随手记（[`QuickNote`]）：支持多条便签、色标、置顶、一键复制与原子落盘；
//! - 纪念日（[`AnniversaryItem`]）：支持每年循环（含 2 月 29 日闰年安全折算）与单次倒数日，自动推算已过天数、距下次天数与第 N 周年；
//! - 实时每秒收入（[`SalaryConfig`]）：按月薪与上下班时间毫秒级计算今日已赚、时薪与每秒收入；
//! - 电子敲木鱼（[`MuyuStore`]）：记录今日/累计功德、飘字预设与纯 Rust 合成清脆木鱼敲击 WAV 音效；
//! - 持久化（[`ToolboxStore`]）：保存至 `%APPDATA%\Pawkit\toolbox.json`，经由 `pawkit_core::fs_util::atomic_write` 崩溃安全落盘。

use chrono::Local;
use pawkit_core::{PluginCategory, PluginMeta, PluginOrigin};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicU64, Ordering};

mod anniversary;
mod muyu;
mod notes;
mod salary;
mod stopwatch;
mod store;
#[cfg(test)]
mod tests;

pub use anniversary::{parse_flexible_date, AnniversaryCalc, AnniversaryItem, AnniversaryKind};
pub use muyu::{
    build_muyu_knock_wav, play_muyu_knock_async, play_muyu_knock_sound, MuyuStore,
    MUYU_PHRASE_PRESETS,
};
pub use notes::{NoteColor, QuickNote};
pub use salary::{SalaryConfig, SalaryDayPhase, SalarySnapshot};
pub use stopwatch::{format_stopwatch_duration, StopwatchLap, StopwatchState};
pub use store::ToolboxStore;

pub const MAX_NOTES: usize = 100;
pub const MAX_NOTE_CONTENT_CHARS: usize = 16_384;
pub const MAX_ANNIVERSARIES: usize = 100;

static NEXT_TOOLBOX_ID: AtomicU64 = AtomicU64::new(1);

pub(crate) fn gen_toolbox_id(prefix: &str) -> String {
    let ts = Local::now().timestamp_millis();
    let seq = NEXT_TOOLBOX_ID.fetch_add(1, Ordering::Relaxed);
    format!("{prefix}-{ts}-{seq}")
}

/// 百宝袋工具箱内置子工具注册枚举（后续新增任意小工具只需扩展此处与 `TOOL_SPECS`）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolboxTool {
    #[default]
    Volume,
    Stopwatch,
    Notes,
    Anniversary,
    Salary,
    Muyu,
    Screenshot,
    WindowPin,
}

/// 单款内置小工具的静态元数据规格表（统一收口插件 ID、短名、全名、描述、胶囊/设置能力与搜索关键词）。
pub(crate) struct ToolMetaSpec {
    pub tool: ToolboxTool,
    pub plugin_id: &'static str,
    pub label: &'static str,
    pub full_name: &'static str,
    pub description: &'static str,
    pub category: PluginCategory,
    pub has_capsule: bool,
    pub has_settings: bool,
    pub keywords: &'static [&'static str],
}

pub(crate) const TOOL_SPECS: [ToolMetaSpec; 8] = [
    ToolMetaSpec {
        tool: ToolboxTool::Volume,
        plugin_id: "toolbox-volume",
        label: "音量混音",
        full_name: "应用音量混音",
        description: "按应用独立调音与静音、实时电平峰表、三种步进算法与设备音量上限保护",
        category: PluginCategory::SystemGuard,
        has_capsule: false,
        has_settings: true,
        keywords: &[
            "volume", "audio", "mixer", "bolume", "音量", "混音", "静音", "上限", "小工具",
        ],
    },
    ToolMetaSpec {
        tool: ToolboxTool::Stopwatch,
        plugin_id: "toolbox-stopwatch",
        label: "秒表",
        full_name: "精准秒表",
        description: "高精度毫秒计时、无限计次与最快/最慢高亮，收起面板后台持续走表",
        category: PluginCategory::Efficiency,
        has_capsule: true,
        has_settings: false,
        keywords: &["stopwatch", "timer", "lap", "秒表", "计时", "计次", "小工具"],
    },
    ToolMetaSpec {
        tool: ToolboxTool::Notes,
        plugin_id: "toolbox-notes",
        label: "便签",
        full_name: "便签随手记",
        description: "多条彩色随手记便签、置顶与一键复制，自动持久化在本机",
        category: PluginCategory::Efficiency,
        has_capsule: false,
        has_settings: false,
        keywords: &["note", "sticky", "memo", "便签", "随手记", "备忘", "小工具"],
    },
    ToolMetaSpec {
        tool: ToolboxTool::Anniversary,
        plugin_id: "toolbox-anniversary",
        label: "纪念日",
        full_name: "纪念日与倒数",
        description: "纪念日、生日与单次倒数日追踪，自动计算已过天数与周年数",
        category: PluginCategory::Efficiency,
        has_capsule: true,
        has_settings: false,
        keywords: &[
            "anniversary",
            "countdown",
            "birthday",
            "纪念日",
            "倒数日",
            "生日",
            "小工具",
        ],
    },
    ToolMetaSpec {
        tool: ToolboxTool::Salary,
        plugin_id: "toolbox-salary",
        label: "每秒收入",
        full_name: "实时每秒收入",
        description: "按月薪与上下班时间实时滚动计算今日已赚金额、时薪与每秒收入",
        category: PluginCategory::Efficiency,
        has_capsule: true,
        has_settings: false,
        keywords: &[
            "salary", "income", "money", "wage", "pay", "每秒收入", "工资", "月薪", "赚钱",
            "摸鱼", "小工具",
        ],
    },
    ToolMetaSpec {
        tool: ToolboxTool::Muyu,
        plugin_id: "toolbox-muyu",
        label: "敲木鱼",
        full_name: "电子敲木鱼",
        description: "点击或空格积功德、飘字动效、清脆合成木鱼音效与自动挂机敲击",
        category: PluginCategory::Health,
        has_capsule: true,
        has_settings: false,
        keywords: &[
            "muyu",
            "wooden-fish",
            "merit",
            "zen",
            "木鱼",
            "敲木鱼",
            "功德",
            "解压",
            "小工具",
        ],
    },
    ToolMetaSpec {
        tool: ToolboxTool::Screenshot,
        plugin_id: "toolbox-screenshot",
        label: "截图",
        full_name: "区域截图与贴图",
        description: "多屏零延迟区域截图、桌面置顶贴图、屏幕取色、7 类标注、离线 OCR、原位翻译与滚动长截图",
        category: PluginCategory::Efficiency,
        has_capsule: false,
        has_settings: true,
        keywords: &[
            "screenshot",
            "capture",
            "snip",
            "pin",
            "ocr",
            "translate",
            "color",
            "截图",
            "贴图",
            "取色",
            "长截图",
            "识字",
            "翻译",
            "小工具",
        ],
    },
    ToolMetaSpec {
        tool: ToolboxTool::WindowPin,
        plugin_id: "toolbox-window-pin",
        label: "窗口图钉",
        full_name: "窗口图钉与透明",
        description: "一键置顶任意外部窗口、实时调节透明度与鼠标穿透，支持全局快捷键与退出自动还原",
        category: PluginCategory::Efficiency,
        has_capsule: true,
        has_settings: true,
        keywords: &[
            "pin",
            "topmost",
            "always-on-top",
            "opacity",
            "alpha",
            "window",
            "图钉",
            "置顶",
            "窗口",
            "透明",
            "穿透",
            "小工具",
        ],
    },
];

impl ToolboxTool {
    pub const ALL: [Self; 8] = [
        Self::Volume,
        Self::Stopwatch,
        Self::Notes,
        Self::Anniversary,
        Self::Salary,
        Self::Muyu,
        Self::Screenshot,
        Self::WindowPin,
    ];

    fn spec(self) -> &'static ToolMetaSpec {
        let idx = self as usize;
        debug_assert_eq!(TOOL_SPECS[idx].tool, self);
        &TOOL_SPECS[idx]
    }

    /// 独立插件 ID（接入 `PluginRegistry` 与 `settings.disabled_plugins`，支持自由安装/移除）。
    pub fn plugin_id(self) -> &'static str {
        self.spec().plugin_id
    }

    pub fn from_plugin_id(id: &str) -> Option<Self> {
        TOOL_SPECS
            .iter()
            .find(|spec| spec.plugin_id == id)
            .map(|spec| spec.tool)
    }

    pub fn is_toolbox_plugin_id(id: &str) -> bool {
        Self::from_plugin_id(id).is_some()
    }

    /// 桌面 App 图标下方的紧凑短名。
    pub fn label(self) -> &'static str {
        self.spec().label
    }

    /// 插件中心与二级页标题展示名。
    pub fn full_name(self) -> &'static str {
        self.spec().full_name
    }

    pub fn description(self) -> &'static str {
        self.spec().description
    }

    pub fn has_capsule(self) -> bool {
        self.spec().has_capsule
    }

    pub fn has_settings(self) -> bool {
        self.spec().has_settings
    }

    pub fn plugin_meta(self) -> PluginMeta {
        let spec = self.spec();
        PluginMeta {
            id: spec.plugin_id.into(),
            name: spec.full_name.into(),
            version: env!("CARGO_PKG_VERSION").into(),
            description: spec.description.into(),
            author: "Pawkit".into(),
            category: spec.category,
            origin: PluginOrigin::Builtin,
            default_enabled: true,
            has_panel: true,
            has_capsule: spec.has_capsule,
            has_settings: spec.has_settings,
            keywords: spec.keywords.iter().map(|k| (*k).to_string()).collect(),
        }
    }

    pub fn is_installed(self, disabled_plugins: &BTreeSet<String>) -> bool {
        !disabled_plugins.contains(self.plugin_id())
    }

    pub fn installed_tools(disabled_plugins: &BTreeSet<String>) -> Vec<Self> {
        Self::ALL
            .into_iter()
            .filter(|t| t.is_installed(disabled_plugins))
            .collect()
    }
}
