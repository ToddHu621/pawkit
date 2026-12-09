//! Pawkit 微内核插件 SDK 与共享基础运行时：
//! - `fs_util`: 数据目录解析、原子落盘与 `HH:MM` 时间解析
//! - `jsonl_tail`: Windows 共享只读打开、换行提交增量 JSONL 尾随读取、头部指纹与超大文件尾部窗口保护
//! - `net`: Windows 系统代理读取与直连/代理回退 HTTP 客户端构建
//! - `media`: 跨模块共享的媒体播放快照与传输控制 DTO
//! - `runtime`: 进程级并发通道 `Lane`、超时挂起回收、滚动诊断日志、资源熔断守护与 WinRT MTA 辅助
//! - `widget`: 插件声明式组件树与胶囊摘要协议
//! - `plugin`: `PawkitPlugin` 微内核契约与 `PluginRegistry` 生命周期调度器
//! - `theme_pack`: 外部主题包 `PawThemePack` 清单结构、颜色解析与校验

pub mod fs_util;
pub mod jsonl_tail;
pub mod media;
pub mod net;
pub mod pet_types;
pub mod plugin;
pub mod probe_guard;
pub mod runtime;
pub mod theme_pack;
pub mod widget;

pub use serde_json;

pub use media::{MediaPlaybackState, MediaSnapshot, MediaThumbnail, MediaTransport};
pub use pet_types::{
    Activity, AssetPaths, EdgeDock, Personality, PetProfile, SittingAction, BRIDGE_CLIPS,
    OPTIONAL_BRIDGE_CLIPS,
};
pub use plugin::{
    NoticeRequest, PawkitPlugin, PetSignal, PluginCategory, PluginInfoSnapshot, PluginMeta,
    PluginOrigin, PluginPanelSnapshot, PluginRegistry, PluginRegistrySnapshot, PluginRunState,
    PluginTickOutput,
};
pub use fs_util::sounds_dir;
pub use theme_pack::{parse_hex_rgba, plugins_dir, themes_dir, PawThemePack, ThemeMode};
pub use widget::{CapsuleSummary, WidgetNode, WidgetTone, WidgetTree};
