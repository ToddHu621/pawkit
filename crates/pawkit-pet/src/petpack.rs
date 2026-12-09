//! `.petpack` 标准多宠物角色包协议：支持将任意毛孩子的动作库、面部关键点与档案打包切换。
//!
//! 目录结构规范（`<name>.petpack/`）：
//! - `pet-manifest.json`：角色档案、性格与资源相对路径声明
//! - `keys/`：关键画格目录（256×256 RGBA 原生动图帧，支持 `.webp` / `.png`）
//! - `actions/`（可选）：直接放置 `.gif` 原生动图文件自动加载
//! - `props.webp` / `props.png`：猫窝/食碗/玩具场景道具图集
//! - `landmarks.json`：全物种通用面部与双眼坐标表（不限眼睛颜色）
//! - `office_file`（可选）：包内办公清单，声明俯首图条、眼点、颈部裁切线和前爪采样。

use crate::jb6_book::Jb6Atlas;
use pawkit_core::fs_util::atomic_write;
use pawkit_core::{AssetPaths, PetProfile};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::io::Read;
use std::path::{Component, Path, PathBuf};

pub const MANIFEST_FILE: &str = "pet-manifest.json";
const MAX_MANIFEST_BYTES: u64 = 256 * 1024;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct PetPackManifest {
    pub format_version: u32,
    pub id: String,
    pub author: String,
    pub description: String,
    pub profile: PetProfile,
    pub motion_file: String,
    pub keys_dir: String,
    pub props_file: String,
    pub landmarks_file: String,
    pub icon_file: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub office_file: Option<String>,
}

impl Default for PetPackManifest {
    fn default() -> Self {
        Self {
            format_version: 1,
            id: "jinbao-ragdoll".into(),
            author: "Pawkit Official".into(),
            description: "海豹手套重点色布偶猫「进宝」（小兜官方内置 1 号真宠角色）".into(),
            profile: PetProfile::default(),
            motion_file: "motion.jb6".into(),
            keys_dir: "keys".into(),
            props_file: "props.png".into(),
            landmarks_file: "landmarks.json".into(),
            icon_file: Some("pawkit.ico".into()),
            office_file: None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct InstalledPetPack {
    pub is_builtin: bool,
    pub pack_dir: Option<PathBuf>,
    pub manifest: PetPackManifest,
}

impl InstalledPetPack {
    pub fn display_title(&self) -> String {
        petpack_breed_label(&self.manifest.id, &self.manifest.profile).to_owned()
    }
}

/// Labels for the role selector. Keep old asset IDs and profile data usable.
pub fn petpack_breed_label<'a>(id: &str, profile: &'a PetProfile) -> &'a str {
    match id {
        "jinbao-ragdoll" => "布偶猫",
        "orange-tabby-real-walk" => "橘虎斑",
        "peek-gray-cat" => "蓝猫",
        "shiba-light-tan" => "柴犬",
        "siamese-seal-point" => "暹罗猫",
        _ if !profile.breed.trim().is_empty() => profile.breed.trim(),
        _ if !profile.name.trim().is_empty() => profile.name.trim(),
        _ => "自定义角色",
    }
}

fn builtin_pack() -> InstalledPetPack {
    InstalledPetPack {
        is_builtin: true,
        pack_dir: None,
        manifest: PetPackManifest::default(),
    }
}

fn normalize_key(value: &str) -> String {
    value.trim().to_lowercase()
}

/// 扫描给定目录中的外部角色包，并保留内置进宝入口。
/// 多个搜索根目录存在相同角色包时，按先扫描的根目录优先去重（保留用户目录覆盖）。
pub fn discover_packs(search_roots: Vec<PathBuf>) -> Vec<InstalledPetPack> {
    let mut list = vec![builtin_pack()];
    let mut seen_dirs: HashSet<PathBuf> = HashSet::new();
    let mut seen_ids: HashSet<String> = HashSet::new();
    let mut seen_dir_names: HashSet<String> = HashSet::new();
    let mut seen_display_keys: HashSet<(String, String)> = HashSet::new();

    for root in search_roots {
        let Ok(entries) = std::fs::read_dir(&root) else {
            continue;
        };
        let mut dirs: Vec<PathBuf> = entries
            .flatten()
            .map(|entry| entry.path())
            .filter(|p| p.is_dir())
            .collect();
        dirs.sort_by(|a, b| {
            let a_name = a
                .file_name()
                .map(|n| n.to_string_lossy().to_lowercase())
                .unwrap_or_default();
            let b_name = b
                .file_name()
                .map(|n| n.to_string_lossy().to_lowercase())
                .unwrap_or_default();
            a_name.cmp(&b_name).then_with(|| a.cmp(b))
        });

        for p in dirs {
            let canonical_path = std::fs::canonicalize(&p).unwrap_or_else(|_| p.clone());
            if seen_dirs.contains(&canonical_path) {
                continue;
            }
            let Ok((manifest, _)) = load_petpack_from_dir(&p) else {
                continue;
            };

            let norm_id = normalize_key(&manifest.id);
            let norm_dir_name = p
                .file_name()
                .map(|n| normalize_key(&n.to_string_lossy()))
                .filter(|s| !s.is_empty());
            let norm_name = normalize_key(&manifest.profile.name);
            let norm_breed = normalize_key(&manifest.profile.breed);
            let display_key = (!norm_name.is_empty() || !norm_breed.is_empty())
                .then_some((norm_name, norm_breed));

            let is_duplicate = (!norm_id.is_empty() && seen_ids.contains(&norm_id))
                || norm_dir_name
                    .as_ref()
                    .is_some_and(|name| seen_dir_names.contains(name))
                || display_key
                    .as_ref()
                    .is_some_and(|key| seen_display_keys.contains(key));
            if is_duplicate {
                continue;
            }

            seen_dirs.insert(canonical_path);
            if !norm_id.is_empty() {
                seen_ids.insert(norm_id);
            }
            if let Some(name) = norm_dir_name {
                seen_dir_names.insert(name);
            }
            if let Some(key) = display_key {
                seen_display_keys.insert(key);
            }
            list.push(InstalledPetPack {
                is_builtin: false,
                pack_dir: Some(p),
                manifest,
            });
        }
    }

    list
}

pub struct LoadedPetPack {
    pub dir: String,
    pub manifest: Option<PetPackManifest>,
    pub paths: AssetPaths,
    pub atlas: Jb6Atlas,
}

pub fn load_pack_atlas(dir: String) -> Result<LoadedPetPack, String> {
    let (manifest, paths) = if dir.trim().is_empty() {
        (None, AssetPaths::discover()?)
    } else {
        let (manifest, paths) = load_petpack_from_dir(Path::new(&dir))?;
        (Some(manifest), paths)
    };
    let atlas = Jb6Atlas::load(&paths)?;
    Ok(LoadedPetPack {
        dir,
        manifest,
        paths,
        atlas,
    })
}

fn read_manifest_capped(path: &Path) -> Result<Vec<u8>, String> {
    let file = std::fs::File::open(path)
        .map_err(|e| format!("未找到角色包清单 {}：{e}", path.display()))?;
    let mut raw = Vec::new();
    file.take(MAX_MANIFEST_BYTES + 1)
        .read_to_end(&mut raw)
        .map_err(|e| format!("读取角色包清单 {} 失败：{e}", path.display()))?;
    if raw.len() as u64 > MAX_MANIFEST_BYTES {
        return Err(format!(
            "角色包清单 {} 体积超过 {} KiB 上限",
            path.display(),
            MAX_MANIFEST_BYTES / 1024
        ));
    }
    Ok(raw)
}

fn validate_safe_relative_path(reference: &str) -> Result<PathBuf, String> {
    let trimmed = reference.trim();
    if trimmed.is_empty() {
        return Err("角色包资源路径不能为空".into());
    }
    if trimmed.contains('\0')
        || trimmed.starts_with('/')
        || trimmed.starts_with('\\')
        || trimmed.contains(':')
    {
        return Err(format!(
            "角色包资源路径非法（禁止绝对路径、UNC 或盘符前缀）：{trimmed}"
        ));
    }
    if trimmed.split(['/', '\\']).any(|seg| seg == "..") {
        return Err(format!("角色包资源路径禁止包含 `..` 上级目录跳转：{trimmed}"));
    }
    let relative = Path::new(trimmed);
    let mut has_normal = false;
    for component in relative.components() {
        match component {
            Component::Normal(_) => has_normal = true,
            Component::CurDir => {}
            Component::Prefix(_) | Component::RootDir | Component::ParentDir => {
                return Err(format!("角色包资源路径非法：{trimmed}"));
            }
        }
    }
    if !has_normal {
        return Err(format!("角色包资源路径无效：{trimmed}"));
    }
    Ok(relative.to_path_buf())
}

fn strip_windows_verbatim_prefix(path: PathBuf) -> PathBuf {
    #[cfg(windows)]
    {
        if let Some(raw) = path.to_str() {
            if let Some(rest) = raw.strip_prefix(r"\\?\") {
                let bytes = rest.as_bytes();
                if bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
                    return PathBuf::from(rest);
                }
            }
        }
    }
    path
}

fn contained_pack_file(
    canon_pack_dir: &Path,
    reference: &str,
    required: bool,
    field_label: &str,
) -> Result<Option<PathBuf>, String> {
    let trimmed = reference.trim();
    if trimmed.is_empty() {
        return if required {
            Err(format!("角色包缺少{field_label}路径"))
        } else {
            Ok(None)
        };
    }
    let relative = validate_safe_relative_path(trimmed)?;
    let candidate = canon_pack_dir.join(&relative);
    let canon = match std::fs::canonicalize(&candidate) {
        Ok(p) => p,
        Err(_) => {
            return if required {
                Err(format!("角色包缺少{field_label}：{}", candidate.display()))
            } else {
                Ok(None)
            };
        }
    };
    if !canon.starts_with(canon_pack_dir) {
        return Err(format!("角色包{field_label}路径越界逃逸角色包目录：{trimmed}"));
    }
    if !canon.is_file() {
        return if required {
            Err(format!("角色包缺少{field_label}：{}", candidate.display()))
        } else {
            Ok(None)
        };
    }
    Ok(Some(strip_windows_verbatim_prefix(canon)))
}

fn sibling_image_reference(reference: &str) -> Option<String> {
    let trimmed = reference.trim();
    let (stem, ext) = trimmed.rsplit_once('.')?;
    if stem.is_empty() || stem.ends_with(['/', '\\']) || ext.contains(['/', '\\']) {
        return None;
    }
    if ext.eq_ignore_ascii_case("png") {
        Some(format!("{stem}.webp"))
    } else if ext.eq_ignore_ascii_case("webp") {
        Some(format!("{stem}.png"))
    } else {
        None
    }
}

fn resolve_pack_image_file(
    canon_pack_dir: &Path,
    rel_path: &str,
    required: bool,
    field_label: &str,
) -> Result<Option<PathBuf>, String> {
    let trimmed = rel_path.trim();
    if trimmed.is_empty() {
        return if required {
            Err(format!("角色包缺少{field_label}路径"))
        } else {
            Ok(None)
        };
    }
    if let Some(found) = contained_pack_file(canon_pack_dir, trimmed, false, field_label)? {
        return Ok(Some(found));
    }
    if let Some(sibling) = sibling_image_reference(trimmed) {
        if let Some(found) = contained_pack_file(canon_pack_dir, &sibling, false, field_label)? {
            return Ok(Some(found));
        }
    }
    if required {
        let relative = validate_safe_relative_path(trimmed)?;
        Err(format!(
            "角色包缺少{field_label}：{}",
            canon_pack_dir.join(relative).display()
        ))
    } else {
        Ok(None)
    }
}

fn contained_pack_dir(
    canon_pack_dir: &Path,
    reference: &str,
    required: bool,
    field_label: &str,
) -> Result<Option<PathBuf>, String> {
    let trimmed = reference.trim();
    if trimmed.is_empty() {
        return if required {
            Err(format!("角色包缺少{field_label}路径"))
        } else {
            Ok(None)
        };
    }
    let relative = validate_safe_relative_path(trimmed)?;
    let candidate = canon_pack_dir.join(&relative);
    let canon = match std::fs::canonicalize(&candidate) {
        Ok(p) => p,
        Err(_) => {
            return if required {
                Err(format!("角色包缺少{field_label}：{}", candidate.display()))
            } else {
                Ok(None)
            };
        }
    };
    if !canon.starts_with(canon_pack_dir) {
        return Err(format!("角色包{field_label}路径越界逃逸角色包目录：{trimmed}"));
    }
    if !canon.is_dir() {
        return if required {
            Err(format!("角色包缺少{field_label}：{}", candidate.display()))
        } else {
            Ok(None)
        };
    }
    Ok(Some(strip_windows_verbatim_prefix(canon)))
}

/// 从指定 `.petpack` 目录解析清单与资产路径。
pub fn load_petpack_from_dir(pack_dir: &Path) -> Result<(PetPackManifest, AssetPaths), String> {
    let canon_pack_dir = std::fs::canonicalize(pack_dir)
        .map_err(|e| format!("未找到角色包目录 {}：{e}", pack_dir.display()))?;
    let manifest_path = contained_pack_file(&canon_pack_dir, MANIFEST_FILE, true, "清单文件")?
        .ok_or_else(|| format!("未找到角色包清单 {}", pack_dir.join(MANIFEST_FILE).display()))?;
    let raw = read_manifest_capped(&manifest_path)?;
    let manifest: PetPackManifest =
        serde_json::from_slice(&raw).map_err(|e| format!("解析角色包清单失败：{e}"))?;

    let motion_jb6 = contained_pack_file(&canon_pack_dir, &manifest.motion_file, false, "动作库")?;
    let keys_dir = contained_pack_dir(&canon_pack_dir, &manifest.keys_dir, true, "关键帧目录")?
        .ok_or_else(|| format!("角色包缺少关键帧目录：{}", manifest.keys_dir))?;
    let actions_dir = contained_pack_dir(&canon_pack_dir, "actions", false, "自定义动图目录")?;
    let props_png =
        resolve_pack_image_file(&canon_pack_dir, &manifest.props_file, true, "场景道具图")?
            .ok_or_else(|| format!("角色包缺少场景道具图：{}", manifest.props_file))?;
    let water_bowl_png =
        resolve_pack_image_file(&canon_pack_dir, "water_bowl.webp", false, "水碗道具图")?;
    let landmarks_json =
        contained_pack_file(&canon_pack_dir, &manifest.landmarks_file, false, "关键点表")?;
    let icon_ico = match manifest.icon_file.as_deref() {
        Some(path) => contained_pack_file(&canon_pack_dir, path, false, "图标文件")?,
        None => None,
    };
    let office_json = match manifest.office_file.as_deref() {
        Some(path) => contained_pack_file(&canon_pack_dir, path, false, "办公模式清单")?,
        None => None,
    };

    Ok((
        manifest,
        AssetPaths {
            motion_jb6,
            keys_dir,
            actions_dir,
            props_png,
            water_bowl_png,
            landmarks_json,
            icon_ico,
            office_json,
        },
    ))
}

/// 根据当前设置加载对应的角色包资产（若自定义包缺失则优雅回退到内置进宝包）。
pub fn resolve_active_assets(active_petpack_dir: &str) -> Result<AssetPaths, String> {
    let trimmed = active_petpack_dir.trim();
    if !trimmed.is_empty() {
        let p = PathBuf::from(trimmed);
        if let Ok((_, paths)) = load_petpack_from_dir(&p) {
            return Ok(paths);
        }
    }
    AssetPaths::discover()
}

/// 在指定的角色包目录中导出标准角色清单模板。
pub fn export_manifest_template(
    petpacks_dir: &Path,
    profile: &PetProfile,
) -> Result<PathBuf, String> {
    let root = petpacks_dir.join("template-sample");
    std::fs::create_dir_all(&root).map_err(|e| format!("创建模板目录失败：{e}"))?;

    let manifest = PetPackManifest {
        format_version: 1,
        id: "my-custom-pet".into(),
        author: "铲屎官".into(),
        description: "将 keys/（或 actions/*.gif）、props.png、landmarks.json 放入同目录并将文件夹改名为 xxx.petpack 即可识别".into(),
        profile: profile.clone(),
        motion_file: String::new(),
        keys_dir: "keys".into(),
        props_file: "props.png".into(),
        landmarks_file: "landmarks.json".into(),
        icon_file: None,
        office_file: None,
    };
    let json = serde_json::to_vec_pretty(&manifest).map_err(|e| e.to_string())?;
    let out_file = root.join(MANIFEST_FILE);
    atomic_write(&out_file, &json).map_err(|e| format!("写入清单失败：{e}"))?;
    Ok(out_file)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selector_shows_short_breeds_for_official_and_legacy_roles() {
        let mut profile = PetProfile {
            name: "探头灰猫".into(),
            breed: "灰色短毛猫".into(),
            ..Default::default()
        };
        for (id, expected) in [
            ("jinbao-ragdoll", "布偶猫"),
            ("orange-tabby-real-walk", "橘虎斑"),
            ("peek-gray-cat", "蓝猫"),
            ("shiba-light-tan", "柴犬"),
            ("siamese-seal-point", "暹罗猫"),
        ] {
            assert_eq!(petpack_breed_label(id, &profile), expected);
        }
        profile.breed = " 三花猫 ".into();
        assert_eq!(petpack_breed_label("my-pet", &profile), "三花猫");
    }

    #[test]
    fn petpack_manifest_round_trip_and_validation() {
        let m = PetPackManifest::default();
        let bytes = serde_json::to_vec_pretty(&m).unwrap();
        let back: PetPackManifest = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(back.id, "jinbao-ragdoll");
        assert_eq!(back.profile.name, "进宝");
    }

    struct TempDirGuard(PathBuf);

    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn write_test_pack(root: &Path, folder: &str, id: &str, author: &str, name: &str, breed: &str) -> PathBuf {
        let pack_dir = root.join(folder);
        std::fs::create_dir_all(pack_dir.join("keys")).unwrap();
        std::fs::write(pack_dir.join("props.png"), b"png").unwrap();
        let manifest = PetPackManifest {
            id: id.into(),
            author: author.into(),
            profile: PetProfile {
                name: name.into(),
                breed: breed.into(),
                ..PetProfile::default()
            },
            ..PetPackManifest::default()
        };
        std::fs::write(
            pack_dir.join(MANIFEST_FILE),
            serde_json::to_vec(&manifest).unwrap(),
        )
        .unwrap();
        pack_dir
    }

    #[test]
    fn discover_packs_deduplicates_across_roots_preferring_first_root() {
        let base = std::env::temp_dir().join(format!(
            "pawkit-petpack-dedup-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&base);
        let _guard = TempDirGuard(base.clone());

        let user_root = base.join("user_petpacks");
        let exe_root = base.join("exe_petpacks");

        let user_tabby = write_test_pack(
            &user_root,
            "orange-tabby-real-walk.petpack",
            "orange-tabby-real-walk",
            "User Override",
            "橘虎斑",
            "实拍步态短毛猫",
        );
        let user_shiba = write_test_pack(
            &user_root,
            "shiba-light-tan.petpack",
            "shiba-light-tan",
            "User Override",
            "柴犬",
            "浅茶棕柴犬",
        );

        // Exact duplicate in second root (same id, dir name, and display tuple).
        write_test_pack(
            &exe_root,
            "orange-tabby-real-walk.petpack",
            "orange-tabby-real-walk",
            "Bundled Copy",
            "橘虎斑",
            "实拍步态短毛猫",
        );
        // Same id with different casing/whitespace and different folder name.
        write_test_pack(
            &exe_root,
            "shiba-bundled.petpack",
            "  SHIBA-LIGHT-TAN ",
            "Bundled Copy",
            "小柴",
            "柴犬",
        );
        // Same display (name, breed) with empty id and different folder name.
        write_test_pack(
            &exe_root,
            "tabby-alias.petpack",
            "",
            "Bundled Copy",
            " 橘虎斑 ",
            " 实拍步态短毛猫 ",
        );
        // Same folder name (case-insensitive) with different id and title.
        write_test_pack(
            &exe_root,
            "SHIBA-LIGHT-TAN.PETPACK",
            "distinct-id-same-folder",
            "Bundled Copy",
            "不同名字",
            "不同品种",
        );
        // Distinct pack only present in second root must be kept.
        let exe_siamese = write_test_pack(
            &exe_root,
            "siamese-seal-point.petpack",
            "siamese-seal-point",
            "Bundled Copy",
            "暹罗猫",
            "奶油海豹重点色短毛猫",
        );

        let packs = discover_packs(vec![user_root, exe_root]);
        assert_eq!(packs.len(), 4, "应仅保留 1 内置 + 3 唯一外部角色包: {packs:?}");
        assert!(packs[0].is_builtin);
        assert_eq!(packs[1].pack_dir.as_deref(), Some(user_tabby.as_path()));
        assert_eq!(packs[1].manifest.author, "User Override");
        assert_eq!(packs[2].pack_dir.as_deref(), Some(user_shiba.as_path()));
        assert_eq!(packs[2].manifest.author, "User Override");
        assert_eq!(packs[3].pack_dir.as_deref(), Some(exe_siamese.as_path()));
        assert_eq!(packs[3].manifest.author, "Bundled Copy");
    }

    #[test]
    fn load_petpack_rejects_unc_absolute_traversal_and_oversized_manifest() {
        let base = std::env::temp_dir().join(format!(
            "pawkit-petpack-security-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&base);
        let _guard = TempDirGuard(base.clone());

        let pack_dir = write_test_pack(
            &base,
            "sec.petpack",
            "sec-test",
            "Tester",
            "测试猫",
            "短毛",
        );
        // 合法相对路径基线可正常加载
        assert!(load_petpack_from_dir(&pack_dir).is_ok());

        let bad_paths = [
            r"\\evil\share\props.png",
            r"C:\Windows\win.ini",
            r"\Windows\win.ini",
            r"C:props.png",
            "../escape",
            r"keys\..\..\escape",
        ];

        for bad in bad_paths {
            // props_file
            let m = PetPackManifest {
                props_file: bad.into(),
                ..PetPackManifest::default()
            };
            std::fs::write(pack_dir.join(MANIFEST_FILE), serde_json::to_vec(&m).unwrap()).unwrap();
            assert!(
                load_petpack_from_dir(&pack_dir).is_err(),
                "props_file `{bad}` 必须被拒绝"
            );

            // keys_dir
            let m = PetPackManifest {
                keys_dir: bad.into(),
                ..PetPackManifest::default()
            };
            std::fs::write(pack_dir.join(MANIFEST_FILE), serde_json::to_vec(&m).unwrap()).unwrap();
            assert!(
                load_petpack_from_dir(&pack_dir).is_err(),
                "keys_dir `{bad}` 必须被拒绝"
            );

            // icon_file
            let m = PetPackManifest {
                icon_file: Some(bad.into()),
                ..PetPackManifest::default()
            };
            std::fs::write(pack_dir.join(MANIFEST_FILE), serde_json::to_vec(&m).unwrap()).unwrap();
            assert!(
                load_petpack_from_dir(&pack_dir).is_err(),
                "icon_file `{bad}` 必须被拒绝"
            );

            // motion_file / landmarks_file / office_file
            let m = PetPackManifest {
                motion_file: bad.into(),
                ..PetPackManifest::default()
            };
            std::fs::write(pack_dir.join(MANIFEST_FILE), serde_json::to_vec(&m).unwrap()).unwrap();
            assert!(
                load_petpack_from_dir(&pack_dir).is_err(),
                "motion_file `{bad}` 必须被拒绝"
            );

            let m = PetPackManifest {
                landmarks_file: bad.into(),
                ..PetPackManifest::default()
            };
            std::fs::write(pack_dir.join(MANIFEST_FILE), serde_json::to_vec(&m).unwrap()).unwrap();
            assert!(
                load_petpack_from_dir(&pack_dir).is_err(),
                "landmarks_file `{bad}` 必须被拒绝"
            );

            let m = PetPackManifest {
                office_file: Some(bad.into()),
                ..PetPackManifest::default()
            };
            std::fs::write(pack_dir.join(MANIFEST_FILE), serde_json::to_vec(&m).unwrap()).unwrap();
            assert!(
                load_petpack_from_dir(&pack_dir).is_err(),
                "office_file `{bad}` 必须被拒绝"
            );
        }

        // 超出 256 KiB 的清单文件应被安全拒绝
        let huge_desc = "a".repeat((MAX_MANIFEST_BYTES as usize) + 1024);
        let huge_manifest = format!(r#"{{"description":"{huge_desc}"}}"#);
        std::fs::write(pack_dir.join(MANIFEST_FILE), huge_manifest).unwrap();
        assert!(
            load_petpack_from_dir(&pack_dir).is_err(),
            "超过 256 KiB 的清单应被拒绝"
        );
    }

    #[test]
    fn load_petpack_resolves_webp_png_sibling_extensions_safely() {
        let base = std::env::temp_dir().join(format!(
            "pawkit-petpack-webp-fallback-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&base);
        let _guard = TempDirGuard(base.clone());

        // 在父目录放置一个诱饵 props.webp，验证 ../props.webp 穿越路径仍被严格拒绝
        std::fs::create_dir_all(&base).unwrap();
        std::fs::write(base.join("props.webp"), b"outside-webp").unwrap();

        // 1. 清单声明 "props.png"，实际磁盘文件为 props.webp
        let pack_webp_only = base.join("webp-only.petpack");
        std::fs::create_dir_all(pack_webp_only.join("keys")).unwrap();
        std::fs::write(pack_webp_only.join("props.webp"), b"webp").unwrap();
        let m1 = PetPackManifest {
            id: "webp-only".into(),
            props_file: "props.png".into(),
            ..PetPackManifest::default()
        };
        std::fs::write(
            pack_webp_only.join(MANIFEST_FILE),
            serde_json::to_vec(&m1).unwrap(),
        )
        .unwrap();
        let (_, paths1) =
            load_petpack_from_dir(&pack_webp_only).expect("props.png manifest + props.webp file");
        assert_eq!(
            paths1.props_png.file_name().and_then(|n| n.to_str()),
            Some("props.webp")
        );

        // 2. 清单声明 "props.webp"，实际磁盘文件为 props.png（兼容旧社区包）
        let pack_png_only = base.join("png-only.petpack");
        std::fs::create_dir_all(pack_png_only.join("keys")).unwrap();
        std::fs::write(pack_png_only.join("props.png"), b"png").unwrap();
        std::fs::write(pack_png_only.join("water_bowl.png"), b"png").unwrap();
        let m2 = PetPackManifest {
            id: "png-only".into(),
            props_file: "props.webp".into(),
            ..PetPackManifest::default()
        };
        std::fs::write(
            pack_png_only.join(MANIFEST_FILE),
            serde_json::to_vec(&m2).unwrap(),
        )
        .unwrap();
        let (_, paths2) =
            load_petpack_from_dir(&pack_png_only).expect("props.webp manifest + props.png file");
        assert_eq!(
            paths2.props_png.file_name().and_then(|n| n.to_str()),
            Some("props.png")
        );
        assert_eq!(
            paths2
                .water_bowl_png
                .as_deref()
                .and_then(|p| p.file_name())
                .and_then(|n| n.to_str()),
            Some("water_bowl.png")
        );

        // 添加 water_bowl.webp 后应优先解析 .webp
        std::fs::write(pack_png_only.join("water_bowl.webp"), b"webp").unwrap();
        let (_, paths2_webp) =
            load_petpack_from_dir(&pack_png_only).expect("water_bowl.webp preferred");
        assert_eq!(
            paths2_webp
                .water_bowl_png
                .as_deref()
                .and_then(|p| p.file_name())
                .and_then(|n| n.to_str()),
            Some("water_bowl.webp")
        );

        // 3. 路径穿越 ../props.webp 即使目标文件存在也必须被拒绝
        let m_escape = PetPackManifest {
            id: "escape".into(),
            props_file: "../props.webp".into(),
            ..PetPackManifest::default()
        };
        std::fs::write(
            pack_png_only.join(MANIFEST_FILE),
            serde_json::to_vec(&m_escape).unwrap(),
        )
        .unwrap();
        assert!(
            load_petpack_from_dir(&pack_png_only).is_err(),
            "props_file `../props.webp` 路径穿越必须被拒绝"
        );
    }
}
