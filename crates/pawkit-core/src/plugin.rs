//! 微内核插件契约（`PawkitPlugin`）与确定性生命周期调度注册表（`PluginRegistry`）。

use crate::widget::{CapsuleSummary, WidgetTree};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

fn default_notice_secs() -> u32 {
    8
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PluginCategory {
    Health,
    Efficiency,
    Info,
    PetCare,
    SystemGuard,
    External,
}

impl PluginCategory {
    pub fn label(self) -> &'static str {
        match self {
            Self::Health => "健康提醒",
            Self::Efficiency => "效率助手",
            Self::Info => "信息胶囊",
            Self::PetCare => "养宠护理",
            Self::SystemGuard => "系统守护",
            Self::External => "扩展插件",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PluginOrigin {
    Builtin,
    External,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PluginRunState {
    Active,
    Disabled,
    NeedsConfig,
    Error,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginMeta {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub author: String,
    pub category: PluginCategory,
    pub origin: PluginOrigin,
    pub default_enabled: bool,
    pub has_panel: bool,
    pub has_capsule: bool,
    pub has_settings: bool,
    pub keywords: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NoticeRequest {
    pub plugin_id: String,
    pub dedup_key: String,
    pub title: String,
    pub body: String,
    #[serde(default)]
    pub urgent: bool,
    #[serde(default)]
    pub action_label: Option<String>,
    #[serde(default)]
    pub action_id: Option<String>,
    #[serde(default)]
    pub action_payload: Option<String>,
    #[serde(default = "default_notice_secs")]
    pub duration_secs: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PetSignal {
    AlertPeek,
    Celebrate,
    Stretch,
    WarmGreet,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PluginTickOutput {
    #[serde(default)]
    pub notices: Vec<NoticeRequest>,
    #[serde(default)]
    pub pet_signals: Vec<PetSignal>,
    #[serde(default)]
    pub capsule: Option<CapsuleSummary>,
    #[serde(default)]
    pub panel: Option<WidgetTree>,
    #[serde(default)]
    pub status_text: Option<String>,
}

impl PluginTickOutput {
    pub fn is_empty(&self) -> bool {
        self.notices.is_empty()
            && self.pet_signals.is_empty()
            && self.capsule.is_none()
            && self.panel.is_none()
            && self.status_text.is_none()
    }
}

pub trait PawkitPlugin: Send {
    fn meta(&self) -> PluginMeta;
    fn on_load(&mut self, _config: &serde_json::Value) {}
    fn on_unload(&mut self) {}
    fn on_tick(&mut self, _now_unix: i64) -> PluginTickOutput {
        PluginTickOutput::default()
    }
    fn handle_action(&mut self, _action_id: &str, _payload: Option<&str>) -> PluginTickOutput {
        PluginTickOutput::default()
    }
    fn current_status(&self) -> (PluginRunState, String) {
        (PluginRunState::Active, "运行中".into())
    }
    fn current_panel(&self) -> Option<WidgetTree> {
        None
    }
    fn current_capsule(&self) -> Option<CapsuleSummary> {
        None
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginInfoSnapshot {
    pub meta: PluginMeta,
    pub enabled: bool,
    pub state: PluginRunState,
    pub status_text: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PluginPanelSnapshot {
    pub plugin_id: String,
    pub name: String,
    pub tree: WidgetTree,
    pub status_text: String,
}

#[derive(Clone, Debug, Default)]
pub struct PluginRegistrySnapshot {
    pub plugins: Vec<PluginInfoSnapshot>,
    pub active_panels: Vec<PluginPanelSnapshot>,
    pub active_capsules: Vec<(String, CapsuleSummary)>,
}

struct PluginEntry {
    id: String,
    plugin: Box<dyn PawkitPlugin>,
    enabled: bool,
    loaded: bool,
    config: serde_json::Value,
    cached_panel: Option<WidgetTree>,
    cached_capsule: Option<CapsuleSummary>,
    cached_status_override: Option<String>,
}

impl PluginEntry {
    fn apply_output(&mut self, out: &PluginTickOutput) {
        if let Some(panel) = &out.panel {
            self.cached_panel = Some(panel.clone());
        }
        if let Some(capsule) = &out.capsule {
            self.cached_capsule = Some(capsule.clone());
        }
        if let Some(status) = &out.status_text {
            self.cached_status_override = Some(status.clone());
        }
    }

    fn clear_cache(&mut self) {
        self.cached_panel = None;
        self.cached_capsule = None;
        self.cached_status_override = None;
    }

    fn info_snapshot(&self) -> PluginInfoSnapshot {
        let meta = self.plugin.meta();
        if !self.enabled {
            return PluginInfoSnapshot {
                meta,
                enabled: false,
                state: PluginRunState::Disabled,
                status_text: "已停用".into(),
            };
        }
        let (state, base_status) = self.plugin.current_status();
        let status_text = if state == PluginRunState::Active {
            self.cached_status_override.clone().unwrap_or(base_status)
        } else {
            base_status
        };
        PluginInfoSnapshot {
            meta,
            enabled: true,
            state,
            status_text,
        }
    }
}

/// 按插入顺序确定性维护已注册插件的生命周期、配置同步、定时调度与动作分发。
#[derive(Default)]
pub struct PluginRegistry {
    entries: Vec<PluginEntry>,
    disabled_ids: BTreeSet<String>,
    saved_configs: BTreeMap<String, serde_json::Value>,
}

impl PluginRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// 注册插件；若同 `id` 已存在则忽略并返回 `false`。
    pub fn register(&mut self, mut plugin: Box<dyn PawkitPlugin>) -> bool {
        let meta = plugin.meta();
        if self.entries.iter().any(|e| e.id == meta.id) {
            return false;
        }
        let enabled = if self.disabled_ids.contains(&meta.id) {
            false
        } else {
            meta.default_enabled
        };
        let config = self
            .saved_configs
            .get(&meta.id)
            .cloned()
            .unwrap_or(serde_json::Value::Null);
        let loaded = if enabled {
            plugin.on_load(&config);
            true
        } else {
            false
        };
        self.entries.push(PluginEntry {
            id: meta.id,
            plugin,
            enabled,
            loaded,
            config,
            cached_panel: None,
            cached_capsule: None,
            cached_status_override: None,
        });
        true
    }

    /// 注册插件，或原位热替换同 `id` 的已有插件（保留顺序、启停状态并正确触发旧卸载与新装载）。
    pub fn register_or_replace(&mut self, mut plugin: Box<dyn PawkitPlugin>) {
        let meta = plugin.meta();
        if let Some(idx) = self.entries.iter().position(|e| e.id == meta.id) {
            let prev = &mut self.entries[idx];
            let enabled = prev.enabled;
            if prev.loaded {
                prev.plugin.on_unload();
            }
            let config = self
                .saved_configs
                .get(&meta.id)
                .cloned()
                .unwrap_or_else(|| prev.config.clone());
            let loaded = if enabled {
                plugin.on_load(&config);
                true
            } else {
                false
            };
            self.entries[idx] = PluginEntry {
                id: meta.id,
                plugin,
                enabled,
                loaded,
                config,
                cached_panel: None,
                cached_capsule: None,
                cached_status_override: None,
            };
        } else {
            let _ = self.register(plugin);
        }
    }

    /// 移除指定插件；若处于装载状态会先调用 `on_unload`。
    pub fn remove(&mut self, id: &str) -> bool {
        if let Some(idx) = self.entries.iter().position(|e| e.id == id) {
            let mut entry = self.entries.remove(idx);
            if entry.loaded {
                entry.plugin.on_unload();
            }
            true
        } else {
            false
        }
    }

    /// 切换插件启停状态；仅在目标存在且状态实际发生变化时触发 `on_load` / `on_unload` 并返回 `true`。
    pub fn set_enabled(&mut self, id: &str, enabled: bool) -> bool {
        if enabled {
            self.disabled_ids.remove(id);
        } else {
            self.disabled_ids.insert(id.to_string());
        }
        let Some(entry) = self.entries.iter_mut().find(|e| e.id == id) else {
            return false;
        };
        if entry.enabled == enabled {
            return false;
        }
        entry.enabled = enabled;
        if enabled {
            if !entry.loaded {
                entry.plugin.on_load(&entry.config);
                entry.loaded = true;
            }
        } else {
            if entry.loaded {
                entry.plugin.on_unload();
                entry.loaded = false;
            }
            entry.clear_cache();
        }
        true
    }

    pub fn is_enabled(&self, id: &str) -> bool {
        self.entries
            .iter()
            .find(|e| e.id == id)
            .is_some_and(|e| e.enabled)
    }

    /// 将持久化停用集合同步至所有已注册插件，并按需触发 `on_load` / `on_unload`。
    pub fn sync_disabled_set(&mut self, disabled: &BTreeSet<String>) {
        self.disabled_ids = disabled.clone();
        for entry in &mut self.entries {
            let should_enable = !disabled.contains(&entry.id);
            if entry.enabled == should_enable {
                continue;
            }
            entry.enabled = should_enable;
            if should_enable {
                if !entry.loaded {
                    entry.plugin.on_load(&entry.config);
                    entry.loaded = true;
                }
            } else {
                if entry.loaded {
                    entry.plugin.on_unload();
                    entry.loaded = false;
                }
                entry.clear_cache();
            }
        }
    }

    /// 将插件配置字典同步至注册表；对配置发生变化的已启用插件自动重新调用 `on_load`。
    pub fn sync_configs(&mut self, configs: &BTreeMap<String, serde_json::Value>) {
        self.saved_configs = configs.clone();
        for entry in &mut self.entries {
            let next = configs
                .get(&entry.id)
                .cloned()
                .unwrap_or(serde_json::Value::Null);
            if entry.config != next {
                entry.config = next;
                if entry.enabled {
                    entry.plugin.on_load(&entry.config);
                    entry.loaded = true;
                }
            }
        }
    }

    /// 按确定性注册顺序驱动所有已启用插件执行 `on_tick`，跳过已停用插件并汇总非空输出。
    pub fn tick_all(&mut self, now_unix: i64) -> Vec<PluginTickOutput> {
        let mut outputs = Vec::new();
        for entry in &mut self.entries {
            if !entry.enabled {
                continue;
            }
            let out = entry.plugin.on_tick(now_unix);
            entry.apply_output(&out);
            if !out.is_empty() {
                outputs.push(out);
            }
        }
        outputs
    }

    /// 向已启用的目标插件派发动作；若插件不存在或已停用则返回 `None`。
    pub fn dispatch_action(
        &mut self,
        plugin_id: &str,
        action_id: &str,
        payload: Option<&str>,
    ) -> Option<PluginTickOutput> {
        let entry = self
            .entries
            .iter_mut()
            .find(|e| e.id == plugin_id && e.enabled)?;
        let out = entry.plugin.handle_action(action_id, payload);
        entry.apply_output(&out);
        Some(out)
    }

    /// 生成供 UI 层零锁渲染的插件元信息、活跃面板与活跃胶囊快照。
    pub fn snapshot(&self) -> PluginRegistrySnapshot {
        let mut plugins = Vec::with_capacity(self.entries.len());
        let mut active_panels = Vec::new();
        let mut active_capsules = Vec::new();

        for entry in &self.entries {
            let info = entry.info_snapshot();
            if entry.enabled {
                if let Some(tree) = entry
                    .plugin
                    .current_panel()
                    .or_else(|| entry.cached_panel.clone())
                {
                    active_panels.push(PluginPanelSnapshot {
                        plugin_id: info.meta.id.clone(),
                        name: info.meta.name.clone(),
                        tree,
                        status_text: info.status_text.clone(),
                    });
                }
                if let Some(capsule) = entry
                    .plugin
                    .current_capsule()
                    .or_else(|| entry.cached_capsule.clone())
                {
                    active_capsules.push((info.meta.id.clone(), capsule));
                }
            }
            plugins.push(info);
        }

        PluginRegistrySnapshot {
            plugins,
            active_panels,
            active_capsules,
        }
    }

    /// 按关键词检索已注册插件（支持多词空白分隔，匹配 ID、名称、简介、作者、分类、关键词与状态文案）。
    pub fn search(&self, query: &str) -> Vec<PluginInfoSnapshot> {
        let terms: Vec<String> = query
            .split_whitespace()
            .map(|t| t.to_lowercase())
            .filter(|t| !t.is_empty())
            .collect();

        self.entries
            .iter()
            .map(PluginEntry::info_snapshot)
            .filter(|info| {
                if terms.is_empty() {
                    return true;
                }
                let id = info.meta.id.to_lowercase();
                let name = info.meta.name.to_lowercase();
                let desc = info.meta.description.to_lowercase();
                let author = info.meta.author.to_lowercase();
                let cat = info.meta.category.label().to_lowercase();
                let status = info.status_text.to_lowercase();
                let keywords: Vec<String> = info
                    .meta
                    .keywords
                    .iter()
                    .map(|k| k.to_lowercase())
                    .collect();

                terms.iter().all(|term| {
                    id.contains(term)
                        || name.contains(term)
                        || desc.contains(term)
                        || author.contains(term)
                        || cat.contains(term)
                        || status.contains(term)
                        || keywords.iter().any(|k| k.contains(term))
                })
            })
            .collect()
    }
}

impl Drop for PluginRegistry {
    fn drop(&mut self) {
        for entry in &mut self.entries {
            if entry.loaded {
                entry.plugin.on_unload();
                entry.loaded = false;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widget::{WidgetNode, WidgetTone};
    use std::sync::{Arc, Mutex};

    #[derive(Default)]
    struct ProbeState {
        loads: Vec<serde_json::Value>,
        unloads: usize,
        ticks: Vec<i64>,
        actions: Vec<(String, Option<String>)>,
    }

    struct ProbePlugin {
        meta: PluginMeta,
        state: Arc<Mutex<ProbeState>>,
        panel_title: Option<String>,
        capsule_text: Option<String>,
    }

    impl ProbePlugin {
        fn new(
            id: &str,
            name: &str,
            category: PluginCategory,
            default_enabled: bool,
            keywords: &[&str],
            state: Arc<Mutex<ProbeState>>,
        ) -> Self {
            Self {
                meta: PluginMeta {
                    id: id.into(),
                    name: name.into(),
                    version: "1.0.0".into(),
                    description: format!("{name} 描述"),
                    author: "Pawkit".into(),
                    category,
                    origin: PluginOrigin::Builtin,
                    default_enabled,
                    has_panel: true,
                    has_capsule: true,
                    has_settings: false,
                    keywords: keywords.iter().map(|s| (*s).to_string()).collect(),
                },
                state,
                panel_title: Some(format!("{name} 面板")),
                capsule_text: Some(format!("{name} 胶囊")),
            }
        }
    }

    impl PawkitPlugin for ProbePlugin {
        fn meta(&self) -> PluginMeta {
            self.meta.clone()
        }

        fn on_load(&mut self, config: &serde_json::Value) {
            self.state.lock().unwrap().loads.push(config.clone());
        }

        fn on_unload(&mut self) {
            self.state.lock().unwrap().unloads += 1;
        }

        fn on_tick(&mut self, now_unix: i64) -> PluginTickOutput {
            self.state.lock().unwrap().ticks.push(now_unix);
            PluginTickOutput {
                notices: vec![NoticeRequest {
                    plugin_id: self.meta.id.clone(),
                    dedup_key: format!("tick-{now_unix}"),
                    title: self.meta.name.clone(),
                    body: "定时提醒".into(),
                    urgent: false,
                    action_label: None,
                    action_id: None,
                    action_payload: None,
                    duration_secs: 8,
                }],
                pet_signals: vec![PetSignal::WarmGreet],
                capsule: None,
                panel: None,
                status_text: Some(format!("已滴答 @{now_unix}")),
            }
        }

        fn handle_action(&mut self, action_id: &str, payload: Option<&str>) -> PluginTickOutput {
            self.state
                .lock()
                .unwrap()
                .actions
                .push((action_id.into(), payload.map(str::to_string)));
            PluginTickOutput {
                pet_signals: vec![PetSignal::Celebrate],
                status_text: Some(format!("执行:{action_id}")),
                ..Default::default()
            }
        }

        fn current_panel(&self) -> Option<WidgetTree> {
            self.panel_title.as_ref().map(|title| WidgetTree {
                title: title.clone(),
                subtitle: None,
                nodes: vec![WidgetNode::Banner {
                    text: "内容".into(),
                    tone: WidgetTone::Accent,
                }],
            })
        }

        fn current_capsule(&self) -> Option<CapsuleSummary> {
            self.capsule_text.as_ref().map(|text| CapsuleSummary {
                text: text.clone(),
                tone: WidgetTone::Sage,
            })
        }
    }

    #[test]
    fn registry_lifecycle_load_unload_tick_action_search_and_snapshot() {
        let s1 = Arc::new(Mutex::new(ProbeState::default()));
        let s2 = Arc::new(Mutex::new(ProbeState::default()));

        let mut reg = PluginRegistry::new();
        assert!(reg.register(Box::new(ProbePlugin::new(
            "water",
            "喝水提醒",
            PluginCategory::Health,
            true,
            &["饮水", "hydrate"],
            Arc::clone(&s1),
        ))));
        // 重复 id 不覆盖
        assert!(!reg.register(Box::new(ProbePlugin::new(
            "water",
            "重复喝水",
            PluginCategory::Health,
            true,
            &[],
            Arc::clone(&s1),
        ))));
        assert!(reg.register(Box::new(ProbePlugin::new(
            "focus",
            "番茄专注",
            PluginCategory::Efficiency,
            false,
            &["pomodoro", "专注"],
            Arc::clone(&s2),
        ))));

        assert_eq!(reg.len(), 2);
        assert!(reg.is_enabled("water"));
        assert!(!reg.is_enabled("focus"));
        assert_eq!(s1.lock().unwrap().loads.len(), 1);
        assert_eq!(s2.lock().unwrap().loads.len(), 0);

        // tick_all 仅执行已启用插件
        let outs = reg.tick_all(1_700_000_000);
        assert_eq!(outs.len(), 1);
        assert_eq!(outs[0].notices[0].plugin_id, "water");
        assert_eq!(s1.lock().unwrap().ticks, vec![1_700_000_000]);
        assert!(s2.lock().unwrap().ticks.is_empty());

        // snapshot 只包含活跃面板与活跃胶囊
        let snap = reg.snapshot();
        assert_eq!(snap.plugins.len(), 2);
        assert_eq!(snap.plugins[0].meta.id, "water");
        assert_eq!(snap.plugins[0].state, PluginRunState::Active);
        assert_eq!(snap.plugins[0].status_text, "已滴答 @1700000000");
        assert_eq!(snap.plugins[1].meta.id, "focus");
        assert_eq!(snap.plugins[1].state, PluginRunState::Disabled);
        assert_eq!(snap.active_panels.len(), 1);
        assert_eq!(snap.active_panels[0].plugin_id, "water");
        assert_eq!(snap.active_capsules.len(), 1);
        assert_eq!(snap.active_capsules[0].0, "water");

        // dispatch_action 忽略未启用插件，命中已启用插件
        assert!(reg.dispatch_action("focus", "start", None).is_none());
        let act = reg
            .dispatch_action("water", "drink", Some("250ml"))
            .unwrap();
        assert_eq!(act.pet_signals, vec![PetSignal::Celebrate]);
        assert_eq!(
            s1.lock().unwrap().actions,
            vec![("drink".to_string(), Some("250ml".to_string()))]
        );

        // 停用 water -> 触发 on_unload；启用 focus -> 触发 on_load
        assert!(reg.set_enabled("water", false));
        assert!(!reg.set_enabled("water", false)); // 幂等
        assert_eq!(s1.lock().unwrap().unloads, 1);

        assert!(reg.set_enabled("focus", true));
        assert_eq!(s2.lock().unwrap().loads.len(), 1);

        // sync_configs 仅对配置变更的已启用插件重新调用 on_load
        let mut cfgs = BTreeMap::new();
        cfgs.insert("focus".into(), serde_json::json!({"minutes": 25}));
        cfgs.insert("water".into(), serde_json::json!({"cups": 8}));
        reg.sync_configs(&cfgs);
        assert_eq!(s2.lock().unwrap().loads.len(), 2);
        assert_eq!(
            s2.lock().unwrap().loads.last().unwrap(),
            &serde_json::json!({"minutes": 25})
        );
        // water 处于停用态，暂不触发 on_load；重新启用时会收到新配置
        assert_eq!(s1.lock().unwrap().loads.len(), 1);
        assert!(reg.set_enabled("water", true));
        assert_eq!(s1.lock().unwrap().loads.len(), 2);
        assert_eq!(
            s1.lock().unwrap().loads.last().unwrap(),
            &serde_json::json!({"cups": 8})
        );

        // search 支持中文分类、英文关键词与空查询
        assert_eq!(reg.search("").len(), 2);
        let found = reg.search("POMODORO");
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].meta.id, "focus");
        let by_cat = reg.search("健康提醒");
        assert_eq!(by_cat.len(), 1);
        assert_eq!(by_cat[0].meta.id, "water");

        // sync_disabled_set 同步停用集合
        let disabled: BTreeSet<String> = ["focus".to_string()].into_iter().collect();
        reg.sync_disabled_set(&disabled);
        assert!(reg.is_enabled("water"));
        assert!(!reg.is_enabled("focus"));
        assert_eq!(s2.lock().unwrap().unloads, 1);

        // register_or_replace 卸载旧实例并原位装载新实例
        let s1_next = Arc::new(Mutex::new(ProbeState::default()));
        reg.register_or_replace(Box::new(ProbePlugin::new(
            "water",
            "喝水提醒 v2",
            PluginCategory::Health,
            true,
            &["饮水"],
            Arc::clone(&s1_next),
        )));
        assert_eq!(s1.lock().unwrap().unloads, 2);
        assert_eq!(s1_next.lock().unwrap().loads.len(), 1);
        assert_eq!(reg.snapshot().plugins[0].meta.name, "喝水提醒 v2");

        // remove 触发 on_unload
        assert!(reg.remove("water"));
        assert_eq!(s1_next.lock().unwrap().unloads, 1);
        assert!(!reg.remove("water"));
    }
}
