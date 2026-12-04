//! 便携式配置备份导出、校验导入与导入前安全留存。

use super::{atomic_write, config_dir, Settings};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub const CONFIG_BACKUP_FORMAT: &str = "pawkit-config-backup";
pub const CONFIG_BACKUP_VERSION: u32 = 1;
pub const MAX_CONFIG_IMPORT_BYTES: usize = 4 * 1024 * 1024;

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

/// 将当前用户配置（以及可选的本机日程 `local-calendar.json`）原子导出到指定 JSON 文件。
pub fn export_config_bundle_to_path(
    settings: &Settings,
    dest: &std::path::Path,
    now: chrono::DateTime<chrono::Local>,
) -> Result<(), String> {
    let local_cal_path = config_dir().join("local-calendar.json");
    let local_calendar_json = std::fs::read(&local_cal_path)
        .ok()
        .filter(|b| b.len() <= 1024 * 1024)
        .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok());
    let bundle = settings.export_portable_bundle(now, local_calendar_json);
    let bytes =
        serde_json::to_vec_pretty(&bundle).map_err(|e| format!("序列化配置备份失败：{e}"))?;
    atomic_write(dest, &bytes).map_err(|e| format!("写入导出文件失败：{e}"))
}

/// 校验并解析配置导入内容：同时兼容标准 `ConfigBackupBundle` 与直接导入的原始 `settings.json`。
pub fn import_config_bundle_from_bytes(
    raw: &[u8],
) -> Result<(Settings, Option<serde_json::Value>), String> {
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
        && !std::path::Path::new(&settings.lyrics_local_dir).is_dir()
    {
        settings.lyrics_local_dir.clear();
    }
    if !settings.calendar_local_ics_path.is_empty()
        && !std::path::Path::new(&settings.calendar_local_ics_path).is_file()
    {
        settings.calendar_local_ics_path.clear();
    }
    settings.sanitize();
    Ok((settings, local_calendar_json))
}

pub fn import_config_bundle_from_path(
    src: &std::path::Path,
) -> Result<(Settings, Option<serde_json::Value>), String> {
    let meta = std::fs::metadata(src).map_err(|e| format!("无法访问所选配置文件：{e}"))?;
    if !meta.is_file() {
        return Err("请选择有效的配置文件".into());
    }
    if meta.len() as usize > MAX_CONFIG_IMPORT_BYTES {
        return Err("配置文件体积超过 4MB 上限，已拒绝读取".into());
    }
    let bytes = std::fs::read(src).map_err(|e| format!("读取配置文件失败：{e}"))?;
    import_config_bundle_from_bytes(&bytes)
}

/// 在覆盖导入配置前自动把本机现有 `settings.json` 留存到 `backups/` 目录，方便随时回滚。
pub fn backup_current_settings_before_import(now: chrono::DateTime<chrono::Local>) -> Option<PathBuf> {
    let src = Settings::path();
    let bytes = std::fs::read(&src).ok()?;
    if bytes.is_empty() {
        return None;
    }
    let dir = config_dir().join("backups");
    let _ = std::fs::create_dir_all(&dir);
    let dest = dir.join(format!(
        "settings-before-import-{}.json",
        now.format("%Y%m%d-%H%M%S")
    ));
    atomic_write(&dest, &bytes).ok()?;
    Some(dest)
}
