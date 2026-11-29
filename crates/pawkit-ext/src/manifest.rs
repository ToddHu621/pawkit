//! 外部插件 `plugin.json` 清单协议、字段校验与目录扫描发现。

use pawkit_core::{PluginCategory, PluginMeta, PluginOrigin};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::{Component, Path, PathBuf};

const MAX_MANIFEST_BYTES: u64 = 256 * 1024;

fn default_schema_version() -> u32 {
    1
}

fn default_version() -> String {
    "0.1.0".into()
}

fn default_category() -> PluginCategory {
    PluginCategory::External
}

fn default_poll_secs() -> u32 {
    30
}

fn default_timeout_ms() -> u32 {
    4000
}

fn default_has_panel() -> bool {
    true
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExternalPluginManifest {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    pub id: String,
    pub name: String,
    #[serde(default = "default_version")]
    pub version: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub author: String,
    #[serde(default = "default_category")]
    pub category: PluginCategory,
    pub entry: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default = "default_poll_secs")]
    pub poll_secs: u32,
    #[serde(default = "default_timeout_ms")]
    pub timeout_ms: u32,
    #[serde(default = "default_has_panel")]
    pub has_panel: bool,
    #[serde(default)]
    pub has_capsule: bool,
    #[serde(default)]
    pub keywords: Vec<String>,
    #[serde(default)]
    pub permissions: Vec<String>,
}

fn is_valid_plugin_id(id: &str) -> bool {
    let bytes = id.as_bytes();
    if bytes.is_empty() || bytes.len() > 64 {
        return false;
    }
    if !bytes[0].is_ascii_alphanumeric() {
        return false;
    }
    bytes
        .iter()
        .all(|b| b.is_ascii_alphanumeric() || *b == b'-' || *b == b'_')
}

fn is_safe_relative_entry(entry: &str) -> bool {
    if entry.is_empty() || entry.contains('\0') {
        return false;
    }
    if entry.starts_with('/') || entry.starts_with('\\') || entry.contains(':') {
        return false;
    }
    if entry.split(['/', '\\']).any(|seg| seg == ".." || seg == ".") {
        return false;
    }
    let path = Path::new(entry);
    let mut has_normal = false;
    for component in path.components() {
        match component {
            Component::Normal(_) => has_normal = true,
            _ => return false,
        }
    }
    has_normal
}

impl ExternalPluginManifest {
    pub fn validate(&self) -> Result<(), String> {
        if self.schema_version != 1 {
            return Err(format!("不支持的插件清单版本：{}", self.schema_version));
        }
        if !is_valid_plugin_id(&self.id) {
            return Err(
                "插件 id 必须为非空 ASCII 字母/数字/短横线/下划线 slug（且以字母或数字开头）"
                    .into(),
            );
        }
        if self.name.trim().is_empty() {
            return Err("插件名称不能为空".into());
        }
        let entry = self.entry.trim();
        if entry.is_empty() {
            return Err("插件入口程序 entry 不能为空".into());
        }
        if entry.contains('\0') {
            return Err("插件入口程序路径包含非法空字符".into());
        }
        if !is_safe_relative_entry(entry) {
            return Err(
                "插件入口路径必须为插件目录内的安全相对路径（禁止绝对路径、UNC、盘符及 `..` 跳转）"
                    .into(),
            );
        }
        Ok(())
    }

    pub fn to_plugin_meta(&self) -> PluginMeta {
        PluginMeta {
            id: self.id.clone(),
            name: self.name.clone(),
            version: self.version.clone(),
            description: self.description.clone(),
            author: self.author.clone(),
            category: self.category,
            origin: PluginOrigin::External,
            default_enabled: false,
            has_panel: self.has_panel,
            has_capsule: self.has_capsule,
            has_settings: false,
            keywords: self.keywords.clone(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiscoveredPlugin {
    pub manifest: ExternalPluginManifest,
    pub plugin_dir: PathBuf,
    pub manifest_path: PathBuf,
}

/// 扫描所有搜索根目录下的直接子目录 `<root>/<dir>/plugin.json`，按 `id` 去重（靠前根目录优先），
/// 并同时返回解析或校验失败的目录错误列表。
pub fn discover_plugin_manifests_with_errors(
    roots: &[PathBuf],
) -> (Vec<DiscoveredPlugin>, Vec<(String, String)>) {
    let mut discovered = Vec::new();
    let mut errors = Vec::new();
    let mut seen_ids = BTreeSet::new();

    for root in roots {
        if !root.exists() {
            continue;
        }
        let entries = match std::fs::read_dir(root) {
            Ok(rd) => rd,
            Err(err) => {
                errors.push((
                    root.display().to_string(),
                    format!("读取插件目录失败：{err}"),
                ));
                continue;
            }
        };

        let mut child_dirs: Vec<PathBuf> = entries
            .filter_map(|e| e.ok().map(|entry| entry.path()))
            .filter(|p| p.is_dir())
            .collect();
        child_dirs.sort();

        for dir in child_dirs {
            let manifest_path = dir.join("plugin.json");
            if !manifest_path.is_file() {
                continue;
            }
            let dir_label = dir
                .file_name()
                .and_then(|s| s.to_str())
                .map(str::to_string)
                .unwrap_or_else(|| dir.display().to_string());

            match std::fs::metadata(&manifest_path) {
                Ok(meta) if meta.len() > MAX_MANIFEST_BYTES => {
                    errors.push((dir_label, "plugin.json 文件体积超过 256 KB 上限".into()));
                    continue;
                }
                Ok(_) => {}
                Err(err) => {
                    errors.push((dir_label, format!("读取 plugin.json 元数据失败：{err}")));
                    continue;
                }
            }

            let raw = match std::fs::read_to_string(&manifest_path) {
                Ok(text) => text,
                Err(err) => {
                    errors.push((dir_label, format!("读取 plugin.json 失败：{err}")));
                    continue;
                }
            };
            let trimmed = raw.trim_start_matches('\u{feff}');
            let manifest: ExternalPluginManifest = match serde_json::from_str(trimmed) {
                Ok(m) => m,
                Err(err) => {
                    errors.push((dir_label, format!("plugin.json 解析失败：{err}")));
                    continue;
                }
            };
            if let Err(err) = manifest.validate() {
                let err_key = if manifest.id.trim().is_empty() {
                    dir_label
                } else {
                    manifest.id.clone()
                };
                errors.push((err_key, err));
                continue;
            }
            if seen_ids.insert(manifest.id.clone()) {
                discovered.push(DiscoveredPlugin {
                    manifest,
                    plugin_dir: dir,
                    manifest_path,
                });
            }
        }
    }

    (discovered, errors)
}

/// 扫描 `<root>/<dir>/plugin.json` 并按 `id` 去重（靠前根目录优先）。
pub fn discover_plugin_manifests(roots: &[PathBuf]) -> Vec<DiscoveredPlugin> {
    discover_plugin_manifests_with_errors(roots).0
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn unique_temp_dir(tag: &str) -> PathBuf {
        static SEQ: AtomicUsize = AtomicUsize::new(0);
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "pawkit-ext-manifest-{tag}-{}-{n}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn minimal_manifest() -> ExternalPluginManifest {
        serde_json::from_str(
            r#"{
                "id": "weather_mini",
                "name": "轻天气",
                "entry": "plugin.cmd"
            }"#,
        )
        .unwrap()
    }

    #[test]
    fn manifest_defaults_and_to_plugin_meta_match_contract() {
        let m = minimal_manifest();
        assert_eq!(m.schema_version, 1);
        assert_eq!(m.version, "0.1.0");
        assert_eq!(m.description, "");
        assert_eq!(m.author, "");
        assert_eq!(m.category, PluginCategory::External);
        assert!(m.args.is_empty());
        assert_eq!(m.poll_secs, 30);
        assert_eq!(m.timeout_ms, 4000);
        assert!(m.has_panel);
        assert!(!m.has_capsule);
        assert!(m.keywords.is_empty());
        assert!(m.permissions.is_empty());
        assert!(m.validate().is_ok());

        let meta = m.to_plugin_meta();
        assert_eq!(meta.id, "weather_mini");
        assert_eq!(meta.name, "轻天气");
        assert_eq!(meta.origin, PluginOrigin::External);
        assert!(!meta.default_enabled);
        assert!(meta.has_panel);
        assert!(!meta.has_capsule);
        assert!(!meta.has_settings);
    }

    #[test]
    fn manifest_validate_rejects_bad_schema_id_name_and_path_traversal() {
        let mut bad_schema = minimal_manifest();
        bad_schema.schema_version = 2;
        assert!(bad_schema.validate().is_err());

        for bad_id in ["", " ", "bad id", "中文", "-leading", "a/b", "a.b"] {
            let mut m = minimal_manifest();
            m.id = bad_id.into();
            assert!(m.validate().is_err(), "id `{bad_id}` 应被拒绝");
        }

        let mut ok_mixed_id = minimal_manifest();
        ok_mixed_id.id = "StockTicker_v2-cn".into();
        assert!(ok_mixed_id.validate().is_ok());

        let mut empty_name = minimal_manifest();
        empty_name.name = "   ".into();
        assert!(empty_name.validate().is_err());

        let mut empty_entry = minimal_manifest();
        empty_entry.entry = " ".into();
        assert!(empty_entry.validate().is_err());

        for bad_entry in [
            "../escape.cmd",
            "../escape.exe",
            "bin/../../escape.exe",
            r"..\escape.bat",
            "..",
            ".",
            "./plugin.cmd",
            r"C:\Windows\System32\cmd.exe",
            r"\Windows\cmd.exe",
            r"C:evil.exe",
            r"\\server\share\x.exe",
            "/usr/bin/sh",
            "plugin.exe:ads",
        ] {
            let mut m = minimal_manifest();
            m.entry = bad_entry.into();
            assert!(m.validate().is_err(), "entry `{bad_entry}` 应被严格拒绝");
        }

        for good_entry in ["plugin.cmd", "hello.cmd", "bin/plugin.exe", "bin/worker.exe", r"scripts\run.cmd"] {
            let mut m = minimal_manifest();
            m.entry = good_entry.into();
            assert!(m.validate().is_ok(), "entry `{good_entry}` 应通过校验");
        }
    }

    #[test]
    fn discover_scans_immediate_subdirs_dedupes_earlier_root_and_reports_errors() {
        let base = unique_temp_dir("discover");
        let root_a = base.join("root_a");
        let root_b = base.join("root_b");
        std::fs::create_dir_all(root_a.join("alpha")).unwrap();
        std::fs::create_dir_all(root_a.join("broken")).unwrap();
        std::fs::create_dir_all(root_a.join("helper_no_manifest")).unwrap();
        std::fs::create_dir_all(root_a.join("nested").join("deep")).unwrap();
        std::fs::create_dir_all(root_b.join("alpha_dup")).unwrap();
        std::fs::create_dir_all(root_b.join("beta")).unwrap();

        std::fs::write(
            root_a.join("alpha").join("plugin.json"),
            r#"{"id":"alpha","name":"优先版本","entry":"run.cmd"}"#,
        )
        .unwrap();
        std::fs::write(
            root_a.join("broken").join("plugin.json"),
            r#"{"id":"bad/id","name":"非法插件","entry":"run.cmd"}"#,
        )
        .unwrap();
        // 二级嵌套不应被扫描
        std::fs::write(
            root_a.join("nested").join("deep").join("plugin.json"),
            r#"{"id":"deep","name":"不应扫描","entry":"run.cmd"}"#,
        )
        .unwrap();
        // 靠后根目录同 id 应被去重
        std::fs::write(
            root_b.join("alpha_dup").join("plugin.json"),
            r#"{"id":"alpha","name":"靠后重复版本","entry":"run.cmd"}"#,
        )
        .unwrap();
        std::fs::write(
            root_b.join("beta").join("plugin.json"),
            r#"{"id":"beta","name":"扩展 Beta","entry":"run.cmd","has_capsule":true}"#,
        )
        .unwrap();

        let roots = vec![base.join("nonexistent"), root_a.clone(), root_b.clone()];
        let (found, errs) = discover_plugin_manifests_with_errors(&roots);

        assert_eq!(found.len(), 2);
        assert_eq!(found[0].manifest.id, "alpha");
        assert_eq!(found[0].manifest.name, "优先版本");
        assert_eq!(found[0].plugin_dir, root_a.join("alpha"));
        assert_eq!(found[1].manifest.id, "beta");
        assert!(found[1].manifest.has_capsule);

        assert_eq!(errs.len(), 1);
        assert_eq!(errs[0].0, "bad/id");

        // 便捷入口函数与主结果一致
        let simple = discover_plugin_manifests(&roots);
        assert_eq!(simple, found);

        let _ = std::fs::remove_dir_all(&base);
    }
}
