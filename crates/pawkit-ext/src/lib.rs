//! Pawkit 外部隔离插件宿主与声明式主题包注册中心：
//! - `manifest`: 外部插件 `plugin.json` 清单协议、校验与目录发现
//! - `runner`: 进程隔离执行器（Windows Job Object + 超时强杀 + 输出上限）与零空转后台协调宿主
//! - `theme_registry`: 外部 `.pawtheme.json` 主题包扫描、校验、排序注册与示例导出

pub mod manifest;
pub mod runner;
pub mod theme_registry;

pub use manifest::{
    discover_plugin_manifests, discover_plugin_manifests_with_errors, DiscoveredPlugin,
    ExternalPluginManifest,
};
pub use runner::{
    run_plugin_once, ExternalPluginHost, ExternalPluginRequest, ExternalPluginResponse,
    ExternalPluginsSnapshot,
};
pub use theme_registry::ThemePackRegistry;
