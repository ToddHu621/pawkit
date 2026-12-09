//! 便携式配置备份导出（`.zip` 含自定义主题包 / 兼容 `.json`）、安全校验导入与导入前滚动留存（最多 5 份）。

use super::{atomic_write, config_dir, Settings};
use serde::{Deserialize, Serialize};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

pub const CONFIG_BACKUP_FORMAT: &str = "pawkit-config-backup";
pub const CONFIG_BACKUP_VERSION: u32 = 1;
pub const MAX_CONFIG_IMPORT_BYTES: usize = 4 * 1024 * 1024;
pub const MAX_ROLLING_BACKUPS: usize = 5;
const MAX_THEME_FILES: usize = 32;
const MAX_SINGLE_THEME_BYTES: usize = 256 * 1024;
const ZIP_CONFIG_ENTRY: &str = "pawkit-config.json";

/// 跨设备迁移用的自包含配置备份结构（纯配置与本地日程，绝不含凭据管理器中的密码与 API 密钥）。
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ConfigBackupBundle {
    pub format: String,
    pub version: u32,
    #[serde(default)]
    pub app_version: String,
    #[serde(default)]
    pub exported_at: String,
    pub settings: Settings,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local_calendar_json: Option<serde_json::Value>,
}

/// 将当前用户配置（以及可选的本机日程与自定义主题包）原子导出到 `.zip` 或 `.json` 文件。
pub fn export_config_bundle_to_path(
    settings: &Settings,
    dest: &Path,
    now: chrono::DateTime<chrono::Local>,
) -> Result<(), String> {
    let base_dir = config_dir();
    export_config_bundle_from_dir(settings, &base_dir, dest, now)
}

pub(crate) fn export_config_bundle_from_dir(
    settings: &Settings,
    base_dir: &Path,
    dest: &Path,
    now: chrono::DateTime<chrono::Local>,
) -> Result<(), String> {
    let local_cal_path = base_dir.join("local-calendar.json");
    let local_calendar_json = std::fs::read(&local_cal_path)
        .ok()
        .filter(|b| b.len() <= 1024 * 1024)
        .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok());
    let bundle = settings.export_portable_bundle(now, local_calendar_json);
    let json_bytes =
        serde_json::to_vec_pretty(&bundle).map_err(|e| format!("序列化配置备份失败：{e}"))?;

    let is_zip = dest
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("zip"));
    if !is_zip {
        return atomic_write(dest, &json_bytes).map_err(|e| format!("写入导出文件失败：{e}"));
    }

    let mut entries: Vec<(String, Vec<u8>)> = vec![(ZIP_CONFIG_ENTRY.to_owned(), json_bytes)];
    let themes_dir = base_dir.join("themes");
    if let Ok(read_dir) = std::fs::read_dir(&themes_dir) {
        let mut theme_files: Vec<PathBuf> = read_dir
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.is_file()
                    && p.file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(is_safe_theme_filename)
            })
            .collect();
        theme_files.sort();
        for p in theme_files.into_iter().take(MAX_THEME_FILES) {
            if let Ok(meta) = std::fs::metadata(&p) {
                if meta.len() as usize <= MAX_SINGLE_THEME_BYTES {
                    if let (Some(fname), Ok(bytes)) =
                        (p.file_name().and_then(|n| n.to_str()), std::fs::read(&p))
                    {
                        entries.push((format!("themes/{fname}"), bytes));
                    }
                }
            }
        }
    }

    let zip_bytes = build_zip_archive(&entries)?;
    atomic_write(dest, &zip_bytes).map_err(|e| format!("写入压缩备份失败：{e}"))
}

fn is_safe_theme_filename(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 128
        && !name.contains(['/', '\\', '\0'])
        && !name.contains("..")
        && name.ends_with(".pawtheme.json")
}

/// 校验并解析配置导入内容：同时兼容 `.zip` 完整备份（配置+主题包）、标准 `ConfigBackupBundle` JSON 与原始 `settings.json`。
pub fn import_config_bundle_from_bytes(
    raw: &[u8],
) -> Result<(Settings, Option<serde_json::Value>), String> {
    let (settings, cal, _themes) = parse_import_bytes_with_themes(raw)?;
    Ok((settings, cal))
}

#[allow(clippy::type_complexity)]
fn parse_import_bytes_with_themes(
    raw: &[u8],
) -> Result<(Settings, Option<serde_json::Value>, Vec<(String, Vec<u8>)>), String> {
    if raw.is_empty() {
        return Err("配置文件为空".into());
    }
    if raw.len() > MAX_CONFIG_IMPORT_BYTES {
        return Err("配置文件体积超过 4MB 上限，已拒绝读取".into());
    }
    if raw.starts_with(b"PK\x03\x04") {
        let extracted = extract_zip_archive(raw)?;
        let cfg_bytes = extracted
            .iter()
            .find(|(name, _)| name == ZIP_CONFIG_ENTRY || name == "settings.json")
            .map(|(_, b)| b.as_slice())
            .ok_or_else(|| "备份压缩包内缺少有效的 pawkit-config.json".to_owned())?;
        let (settings, cal) = parse_config_json_bytes(cfg_bytes)?;
        let mut safe_themes = Vec::new();
        for (name, bytes) in extracted {
            if let Some(fname) = name.strip_prefix("themes/") {
                if is_safe_theme_filename(fname)
                    && bytes.len() <= MAX_SINGLE_THEME_BYTES
                    && serde_json::from_slice::<pawkit_core::PawThemePack>(&bytes).is_ok()
                {
                    safe_themes.push((fname.to_owned(), bytes));
                    if safe_themes.len() >= MAX_THEME_FILES {
                        break;
                    }
                }
            }
        }
        return Ok((settings, cal, safe_themes));
    }
    let (settings, cal) = parse_config_json_bytes(raw)?;
    Ok((settings, cal, Vec::new()))
}

fn parse_config_json_bytes(raw: &[u8]) -> Result<(Settings, Option<serde_json::Value>), String> {
    if raw.is_empty() {
        return Err("配置文件为空".into());
    }
    if raw.len() > MAX_CONFIG_IMPORT_BYTES {
        return Err("配置文件体积超过 4MB 上限，已拒绝读取".into());
    }
    let body = raw.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(raw);
    let root: serde_json::Value =
        serde_json::from_slice(body).map_err(|e| format!("配置文件 JSON 格式无效：{e}"))?;
    let Some(obj) = root.as_object() else {
        return Err("所选文件不是有效的小兜配置文件".into());
    };

    let (mut settings, local_calendar_json) =
        if obj.get("format").and_then(|v| v.as_str()) == Some(CONFIG_BACKUP_FORMAT) {
            let bundle: ConfigBackupBundle = serde_json::from_value(root)
                .map_err(|e| format!("解析小兜配置备份失败：{e}"))?;
            if bundle.version == 0 || bundle.version > CONFIG_BACKUP_VERSION {
                return Err(format!(
                    "备份格式版本 v{} 高于当前客户端支持上限，请先升级小兜",
                    bundle.version
                ));
            }
            (bundle.settings, bundle.local_calendar_json)
        } else {
            let looks_like_settings = [
                "desktop_skin",
                "paw_anchor_mode",
                "capsule_order",
                "paw_enabled_tabs",
                "profile",
                "ai_quota",
                "stock_watch",
                "schema_version",
            ]
            .iter()
            .any(|k| obj.contains_key(*k));
            if !looks_like_settings {
                return Err("所选 JSON 文件不是有效的小兜配置备份".into());
            }
            let parsed: Settings = serde_json::from_value(root)
                .map_err(|e| format!("解析原始设置文件失败：{e}"))?;
            (parsed, None)
        };

    settings.migrate_legacy();
    settings.full_pos = None;
    settings.compact_pos = None;
    settings.edge_dock_anchor_px = None;
    settings.paw_top_monitor = None;
    settings.paw_top_display_id = None;
    settings.paw_free_monitor = None;
    settings.render_compat_reason.clear();
    if !settings.lyrics_local_dir.is_empty()
        && !Path::new(&settings.lyrics_local_dir).is_dir()
    {
        settings.lyrics_local_dir.clear();
    }
    if !settings.calendar_local_ics_path.is_empty()
        && !Path::new(&settings.calendar_local_ics_path).is_file()
    {
        settings.calendar_local_ics_path.clear();
    }
    settings.sanitize();
    Ok((settings, local_calendar_json))
}

pub fn import_config_bundle_from_path(
    src: &Path,
) -> Result<(Settings, Option<serde_json::Value>), String> {
    import_config_bundle_into_dir(src, &config_dir())
}

pub(crate) fn import_config_bundle_into_dir(
    src: &Path,
    target_base_dir: &Path,
) -> Result<(Settings, Option<serde_json::Value>), String> {
    let meta = std::fs::metadata(src).map_err(|e| format!("无法访问所选配置文件：{e}"))?;
    if !meta.is_file() {
        return Err("请选择有效的配置文件".into());
    }
    if meta.len() as usize > MAX_CONFIG_IMPORT_BYTES {
        return Err("配置文件体积超过 4MB 上限，已拒绝读取".into());
    }
    let bytes = std::fs::read(src).map_err(|e| format!("读取配置文件失败：{e}"))?;
    let (settings, cal, themes) = parse_import_bytes_with_themes(&bytes)?;
    if !themes.is_empty() {
        let themes_dir = target_base_dir.join("themes");
        let _ = std::fs::create_dir_all(&themes_dir);
        for (fname, content) in themes {
            let _ = atomic_write(&themes_dir.join(fname), &content);
        }
    }
    Ok((settings, cal))
}

/// 在覆盖导入配置前自动把本机现有 `settings.json` 留存到 `backups/` 目录，并按滚动上限保留最近 5 份。
pub fn backup_current_settings_before_import(now: chrono::DateTime<chrono::Local>) -> Option<PathBuf> {
    let src = Settings::path();
    let dir = config_dir().join("backups");
    backup_file_with_rolling_cap(&src, &dir, now, MAX_ROLLING_BACKUPS)
}

pub(crate) fn backup_file_with_rolling_cap(
    src: &Path,
    backup_dir: &Path,
    now: chrono::DateTime<chrono::Local>,
    max_keep: usize,
) -> Option<PathBuf> {
    let bytes = std::fs::read(src).ok()?;
    if bytes.is_empty() {
        return None;
    }
    let _ = std::fs::create_dir_all(backup_dir);
    let dest = backup_dir.join(format!(
        "settings-before-import-{}-{:03}.json",
        now.format("%Y%m%d-%H%M%S"),
        now.timestamp_subsec_millis()
    ));
    atomic_write(&dest, &bytes).ok()?;
    prune_old_backups_in_dir(backup_dir, max_keep);
    Some(dest)
}

fn prune_old_backups_in_dir(dir: &Path, max_keep: usize) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<(String, PathBuf)> = entries
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            if !p.is_file() {
                return None;
            }
            let name = p.file_name()?.to_str()?.to_owned();
            if name.starts_with("settings-before-import-") && name.ends_with(".json") {
                Some((name, p))
            } else {
                None
            }
        })
        .collect();
    files.sort_by(|a, b| a.0.cmp(&b.0));
    if files.len() > max_keep {
        let remove_n = files.len() - max_keep;
        for (_, p) in files.into_iter().take(remove_n) {
            let _ = std::fs::remove_file(p);
        }
    }
}

/// 纯 Rust 最小 Deflate ZIP 打包器（复用已有 `flate2` + `crc32fast`，零新增依赖）。
fn build_zip_archive(files: &[(String, Vec<u8>)]) -> Result<Vec<u8>, String> {
    use flate2::write::DeflateEncoder;
    use flate2::Compression;

    let mut out = Vec::new();
    let mut central = Vec::new();
    let count = u16::try_from(files.len()).map_err(|_| "文件数量过多".to_owned())?;

    for (name, data) in files {
        let name_bytes = name.as_bytes();
        let name_len = u16::try_from(name_bytes.len()).map_err(|_| "文件名过长".to_owned())?;
        let crc = crc32fast::hash(data);
        let uncomp_len = u32::try_from(data.len()).map_err(|_| "文件过大".to_owned())?;

        let mut enc = DeflateEncoder::new(Vec::new(), Compression::default());
        enc.write_all(data)
            .map_err(|e| format!("压缩配置失败：{e}"))?;
        let comp = enc.finish().map_err(|e| format!("完成压缩失败：{e}"))?;
        let comp_len = u32::try_from(comp.len()).map_err(|_| "压缩数据过大".to_owned())?;
        let local_offset = u32::try_from(out.len()).map_err(|_| "压缩包过大".to_owned())?;

        // Local file header
        out.extend_from_slice(&0x0403_4B50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes()); // version needed
        out.extend_from_slice(&0x0800u16.to_le_bytes()); // UTF-8 flag
        out.extend_from_slice(&8u16.to_le_bytes()); // Deflate
        out.extend_from_slice(&0u16.to_le_bytes()); // mod time
        out.extend_from_slice(&0u16.to_le_bytes()); // mod date
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&comp_len.to_le_bytes());
        out.extend_from_slice(&uncomp_len.to_le_bytes());
        out.extend_from_slice(&name_len.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // extra len
        out.extend_from_slice(name_bytes);
        out.extend_from_slice(&comp);

        // Central directory header
        central.extend_from_slice(&0x0201_4B50u32.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes()); // made by
        central.extend_from_slice(&20u16.to_le_bytes()); // needed
        central.extend_from_slice(&0x0800u16.to_le_bytes()); // UTF-8
        central.extend_from_slice(&8u16.to_le_bytes()); // Deflate
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&comp_len.to_le_bytes());
        central.extend_from_slice(&uncomp_len.to_le_bytes());
        central.extend_from_slice(&name_len.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes()); // extra
        central.extend_from_slice(&0u16.to_le_bytes()); // comment
        central.extend_from_slice(&0u16.to_le_bytes()); // disk
        central.extend_from_slice(&0u16.to_le_bytes()); // internal attr
        central.extend_from_slice(&0u32.to_le_bytes()); // external attr
        central.extend_from_slice(&local_offset.to_le_bytes());
        central.extend_from_slice(name_bytes);
    }

    let cd_offset = u32::try_from(out.len()).map_err(|_| "压缩包过大".to_owned())?;
    let cd_size = u32::try_from(central.len()).map_err(|_| "目录区过大".to_owned())?;
    out.extend_from_slice(&central);

    // End of central directory record
    out.extend_from_slice(&0x0605_4B50u32.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    Ok(out)
}

/// 纯 Rust 安全 ZIP 解包器（通过中央目录定位，支持 Store(0) 与 Deflate(8)，限制总解压体积防 ZIP 炸弹）。
fn extract_zip_archive(raw: &[u8]) -> Result<Vec<(String, Vec<u8>)>, String> {
    use flate2::read::DeflateDecoder;

    const MAX_TOTAL_UNCOMPRESSED: usize = 8 * 1024 * 1024;
    if raw.len() < 22 {
        return Err("ZIP 备份文件不完整".into());
    }
    let search_start = raw.len().saturating_sub(65_557);
    let eocd_pos = (search_start..=raw.len() - 22)
        .rev()
        .find(|&i| raw[i..i + 4] == 0x0605_4B50u32.to_le_bytes())
        .ok_or_else(|| "ZIP 中央目录结束标记缺失".to_owned())?;

    let entry_count = u16::from_le_bytes([raw[eocd_pos + 10], raw[eocd_pos + 11]]) as usize;
    let cd_size = u32::from_le_bytes([
        raw[eocd_pos + 12],
        raw[eocd_pos + 13],
        raw[eocd_pos + 14],
        raw[eocd_pos + 15],
    ]) as usize;
    let cd_offset = u32::from_le_bytes([
        raw[eocd_pos + 16],
        raw[eocd_pos + 17],
        raw[eocd_pos + 18],
        raw[eocd_pos + 19],
    ]) as usize;

    if cd_offset.saturating_add(cd_size) > raw.len() || entry_count > 128 {
        return Err("ZIP 中央目录超出边界或条目过多".into());
    }

    let mut out = Vec::new();
    let mut pos = cd_offset;
    let mut total_uncomp = 0usize;
    for _ in 0..entry_count {
        if pos + 46 > raw.len() || raw[pos..pos + 4] != 0x0201_4B50u32.to_le_bytes() {
            return Err("ZIP 中央目录记录损坏".into());
        }
        let method = u16::from_le_bytes([raw[pos + 10], raw[pos + 11]]);
        let expected_crc = u32::from_le_bytes([
            raw[pos + 16],
            raw[pos + 17],
            raw[pos + 18],
            raw[pos + 19],
        ]);
        let comp_size = u32::from_le_bytes([
            raw[pos + 20],
            raw[pos + 21],
            raw[pos + 22],
            raw[pos + 23],
        ]) as usize;
        let uncomp_size = u32::from_le_bytes([
            raw[pos + 24],
            raw[pos + 25],
            raw[pos + 26],
            raw[pos + 27],
        ]) as usize;
        let name_len = u16::from_le_bytes([raw[pos + 28], raw[pos + 29]]) as usize;
        let extra_len = u16::from_le_bytes([raw[pos + 30], raw[pos + 31]]) as usize;
        let comment_len = u16::from_le_bytes([raw[pos + 32], raw[pos + 33]]) as usize;
        let local_off = u32::from_le_bytes([
            raw[pos + 42],
            raw[pos + 43],
            raw[pos + 44],
            raw[pos + 45],
        ]) as usize;

        if pos + 46 + name_len + extra_len + comment_len > raw.len() {
            return Err("ZIP 条目元信息越界".into());
        }
        let name = String::from_utf8_lossy(&raw[pos + 46..pos + 46 + name_len]).into_owned();
        pos += 46 + name_len + extra_len + comment_len;

        if name.ends_with('/') {
            continue;
        }
        if total_uncomp.saturating_add(uncomp_size) > MAX_TOTAL_UNCOMPRESSED {
            return Err("ZIP 解压后体积超过安全上限".into());
        }
        if local_off + 30 > raw.len() || raw[local_off..local_off + 4] != 0x0403_4B50u32.to_le_bytes()
        {
            return Err("ZIP 本地文件头损坏".into());
        }
        let l_name_len = u16::from_le_bytes([raw[local_off + 26], raw[local_off + 27]]) as usize;
        let l_extra_len = u16::from_le_bytes([raw[local_off + 28], raw[local_off + 29]]) as usize;
        let data_start = local_off + 30 + l_name_len + l_extra_len;
        let data_end = data_start.saturating_add(comp_size);
        if data_end > raw.len() {
            return Err("ZIP 压缩数据越界".into());
        }
        let comp_slice = &raw[data_start..data_end];
        let mut data = Vec::with_capacity(uncomp_size.min(MAX_TOTAL_UNCOMPRESSED));
        match method {
            0 => data.extend_from_slice(comp_slice),
            8 => {
                let dec = DeflateDecoder::new(comp_slice);
                dec.take((MAX_TOTAL_UNCOMPRESSED - total_uncomp + 1) as u64)
                    .read_to_end(&mut data)
                    .map_err(|e| format!("解压 ZIP 条目失败：{e}"))?;
            }
            _ => return Err(format!("不支持的 ZIP 压缩方式 ({method})")),
        }
        if data.len() > MAX_TOTAL_UNCOMPRESSED - total_uncomp {
            return Err("ZIP 实际解压体积超限".into());
        }
        if crc32fast::hash(&data) != expected_crc {
            return Err(format!("ZIP 条目 {name} CRC32 校验失败"));
        }
        total_uncomp += data.len();
        out.push((name, data));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zip_backup_round_trips_settings_and_custom_themes_and_caps_rolling_backups() {
        let root = std::env::temp_dir().join(format!(
            "pawkit-zip-backup-test-{}-{}",
            std::process::id(),
            chrono::Local::now().timestamp_millis()
        ));
        let src_dir = root.join("src_cfg");
        let dst_dir = root.join("dst_cfg");
        let backups_dir = root.join("backups");
        std::fs::create_dir_all(src_dir.join("themes")).unwrap();
        std::fs::create_dir_all(&dst_dir).unwrap();

        let sample_theme = serde_json::json!({
            "id": "matcha-test",
            "name": "抹茶测试",
            "mode": "light",
            "paper": "#F5F7F2",
            "ink": "#1F2A22",
            "accent": "#3E7A57"
        });
        std::fs::write(
            src_dir.join("themes").join("matcha-test.pawtheme.json"),
            serde_json::to_vec_pretty(&sample_theme).unwrap(),
        )
        .unwrap();

        let settings = Settings {
            water_goal_cups: 11,
            oled_pixel_shift: true,
            ..Settings::default()
        };
        let zip_path = root.join("pawkit-backup.zip");
        let now = chrono::Local::now();
        export_config_bundle_from_dir(&settings, &src_dir, &zip_path, now).unwrap();

        let (imported, _cal) = import_config_bundle_into_dir(&zip_path, &dst_dir).unwrap();
        assert_eq!(imported.water_goal_cups, 11);
        assert!(imported.oled_pixel_shift);
        assert!(
            dst_dir.join("themes").join("matcha-test.pawtheme.json").is_file(),
            "custom theme pack inside ZIP backup must be restored"
        );

        // 验证滚动备份上限严格保留最近 5 份
        let dummy_settings = root.join("settings.json");
        std::fs::write(&dummy_settings, b"{\"schema_version\":2}").unwrap();
        for i in 0..8i64 {
            let ts = now + chrono::Duration::seconds(i);
            let _ = backup_file_with_rolling_cap(&dummy_settings, &backups_dir, ts, 5);
        }
        let kept = std::fs::read_dir(&backups_dir)
            .unwrap()
            .flatten()
            .count();
        assert_eq!(kept, 5, "rolling backups must be capped at 5");

        let _ = std::fs::remove_dir_all(&root);
    }
}
