//! 声明式外部主题包（`*.pawtheme.json`）扫描、校验、去重排序注册表与示例导出。

use pawkit_core::{PawThemePack, ThemeMode};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

const THEME_FILE_SUFFIX: &str = ".pawtheme.json";
const MAX_THEME_FILE_BYTES: u64 = 512 * 1024;

#[derive(Clone, Debug, Default)]
pub struct ThemePackRegistry {
    roots: Vec<PathBuf>,
    packs: Vec<PawThemePack>,
    load_errors: Vec<(String, String)>,
}

impl ThemePackRegistry {
    /// 扫描全部搜索根目录下的 `*.pawtheme.json`，校验并按名称排序注册（同 `id` 靠前根目录优先）。
    pub fn scan(roots: &[PathBuf]) -> Self {
        let mut registry = Self {
            roots: roots.to_vec(),
            packs: Vec::new(),
            load_errors: Vec::new(),
        };
        registry.reload();
        registry
    }

    /// 重新扫描所有已配置搜索目录并刷新有效主题包与错误列表。
    pub fn reload(&mut self) {
        self.packs.clear();
        self.load_errors.clear();
        let mut seen_ids = BTreeSet::new();

        for root in &self.roots {
            if !root.exists() {
                continue;
            }
            let entries = match std::fs::read_dir(root) {
                Ok(rd) => rd,
                Err(err) => {
                    self.load_errors.push((
                        root.display().to_string(),
                        format!("读取主题目录失败：{err}"),
                    ));
                    continue;
                }
            };

            let mut files: Vec<PathBuf> = entries
                .filter_map(|e| e.ok().map(|entry| entry.path()))
                .filter(|path| {
                    path.is_file()
                        && path
                            .file_name()
                            .and_then(|n| n.to_str())
                            .is_some_and(|n| n.to_ascii_lowercase().ends_with(THEME_FILE_SUFFIX))
                })
                .collect();
            files.sort();

            for path in files {
                let label = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .map(str::to_string)
                    .unwrap_or_else(|| path.display().to_string());

                match std::fs::metadata(&path) {
                    Ok(meta) if meta.len() > MAX_THEME_FILE_BYTES => {
                        self.load_errors
                            .push((label, "主题包文件体积超过 512 KB 上限".into()));
                        continue;
                    }
                    Ok(_) => {}
                    Err(err) => {
                        self.load_errors
                            .push((label, format!("读取主题包元数据失败：{err}")));
                        continue;
                    }
                }

                let raw = match std::fs::read_to_string(&path) {
                    Ok(s) => s,
                    Err(err) => {
                        self.load_errors
                            .push((label, format!("读取主题包失败：{err}")));
                        continue;
                    }
                };
                let trimmed = raw.trim_start_matches('\u{feff}');
                let pack: PawThemePack = match serde_json::from_str(trimmed) {
                    Ok(p) => p,
                    Err(err) => {
                        self.load_errors
                            .push((label, format!("主题包 JSON 解析失败：{err}")));
                        continue;
                    }
                };
                if pack.schema_version != 1 {
                    self.load_errors.push((
                        label,
                        format!("不支持的主题包版本：{}", pack.schema_version),
                    ));
                    continue;
                }
                if let Err(err) = pack.validate() {
                    self.load_errors.push((label, err));
                    continue;
                }
                if seen_ids.insert(pack.id.clone()) {
                    self.packs.push(pack);
                }
            }
        }

        self.packs
            .sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.id.cmp(&b.id)));
    }

    pub fn packs(&self) -> &[PawThemePack] {
        &self.packs
    }

    pub fn get(&self, id: &str) -> Option<&PawThemePack> {
        self.packs.iter().find(|p| p.id == id)
    }

    pub fn load_errors(&self) -> &[(String, String)] {
        &self.load_errors
    }

    /// 导出可直接加载与二次修改的示例主题包到目标目录。
    pub fn export_sample_theme(dest_dir: &Path) -> Result<PathBuf, String> {
        let sample = PawThemePack {
            schema_version: 1,
            id: "matcha-latte".into(),
            name: "抹茶拿铁（示例）".into(),
            author: "Pawkit".into(),
            version: "1.0.0".into(),
            description: "柔和抹茶绿与燕麦纸感示例主题，修改色值后重载即可生效".into(),
            mode: ThemeMode::Light,
            paper: "#F6F8F3".into(),
            ink: "#223026".into(),
            accent: "#4E8B63".into(),
            primary_button_fill: Some("#3F7A54".into()),
            glass_alpha: 232,
            uses_backdrop_blur: true,
            is_borderless_black: false,
            overrides: BTreeMap::from([("card_border".into(), "#D6E3D7CC".into())]),
        };
        sample.validate()?;
        let json = serde_json::to_string_pretty(&sample)
            .map_err(|e| format!("序列化示例主题失败：{e}"))?;
        let dest_path = dest_dir.join(format!("{}{THEME_FILE_SUFFIX}", sample.id));
        pawkit_core::fs_util::atomic_write(&dest_path, json.as_bytes())
            .map_err(|e| format!("写入示例主题文件失败：{e}"))?;
        Ok(dest_path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn unique_temp_dir(tag: &str) -> PathBuf {
        static SEQ: AtomicUsize = AtomicUsize::new(0);
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "pawkit-ext-theme-{tag}-{}-{n}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn scan_loads_valid_packs_sorts_by_name_dedupes_and_rejects_invalid_hex() {
        let base = unique_temp_dir("scan");
        let root_a = base.join("a");
        let root_b = base.join("b");
        std::fs::create_dir_all(&root_a).unwrap();
        std::fs::create_dir_all(&root_b).unwrap();

        // 有效主题 1（名字排在后面，验证按名称排序）
        std::fs::write(
            root_a.join("zeta.pawtheme.json"),
            r##"{
                "id": "zeta-night",
                "name": "Zeta 午夜",
                "mode": "dark",
                "paper": "#12151B",
                "ink": "#F1F5FA",
                "accent": "#5C9CFF"
            }"##,
        )
        .unwrap();

        // 无效十六进制色值 -> 应被拒绝并记录至 load_errors
        std::fs::write(
            root_a.join("bad_hex.pawtheme.json"),
            r##"{
                "id": "bad-hex",
                "name": "坏颜色",
                "mode": "light",
                "paper": "#FFFFFF",
                "ink": "#111111",
                "accent": "not-a-hex"
            }"##,
        )
        .unwrap();

        // 非主题扩展名 -> 忽略，不报错误
        std::fs::write(root_a.join("readme.txt"), "ignore me").unwrap();

        // 靠后根目录同 id -> 应被去重
        std::fs::write(
            root_b.join("zeta_dup.pawtheme.json"),
            r##"{
                "id": "zeta-night",
                "name": "Zeta 重复项",
                "mode": "dark",
                "paper": "#000000",
                "ink": "#FFFFFF",
                "accent": "#FF0000"
            }"##,
        )
        .unwrap();

        // 有效主题 2（名字排在前面）
        std::fs::write(
            root_b.join("amber.pawtheme.json"),
            r##"{
                "id": "amber-paper",
                "name": "Amber 暖纸",
                "mode": "light",
                "paper": "#FCF7EE",
                "ink": "#2B2118",
                "accent": "#D6822E"
            }"##,
        )
        .unwrap();

        let reg = ThemePackRegistry::scan(&[base.join("missing"), root_a, root_b]);

        assert_eq!(reg.packs().len(), 2);
        assert_eq!(reg.packs()[0].id, "amber-paper");
        assert_eq!(reg.packs()[1].id, "zeta-night");
        assert_eq!(reg.packs()[1].name, "Zeta 午夜");
        assert!(reg.get("amber-paper").is_some());
        assert!(reg.get("missing-id").is_none());

        assert_eq!(reg.load_errors().len(), 1);
        assert_eq!(reg.load_errors()[0].0, "bad_hex.pawtheme.json");
        assert!(reg.load_errors()[0].1.contains("accent"));

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn export_sample_theme_writes_valid_pack_and_reload_discovers_it() {
        let dir = unique_temp_dir("export");
        let mut reg = ThemePackRegistry::scan(std::slice::from_ref(&dir));
        assert!(reg.packs().is_empty());
        assert!(reg.load_errors().is_empty());

        let exported = ThemePackRegistry::export_sample_theme(&dir).unwrap();
        assert!(exported.is_file());
        assert!(exported
            .file_name()
            .unwrap()
            .to_str()
            .unwrap()
            .ends_with(".pawtheme.json"));

        reg.reload();
        assert_eq!(reg.packs().len(), 1);
        assert!(reg.load_errors().is_empty());
        let sample = reg.get("matcha-latte").unwrap();
        assert!(sample.validate().is_ok());
        assert_eq!(sample.mode, ThemeMode::Light);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
