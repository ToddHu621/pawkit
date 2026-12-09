//! 用户数据目录定位、崩溃安全原子落盘与 `HH:MM` 时间解析。

use std::ffi::OsString;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::OnceLock;

/// 新版标准用户数据目录名（`%APPDATA%\Pawkit`）。
pub const DATA_DIR_NAME: &str = "Pawkit";
/// 历史版本用户数据目录名（`%APPDATA%\Peeko`，首次升级自动无感迁移至 `Pawkit`）。
pub const LEGACY_DATA_DIR_NAME: &str = "Peeko";

const MAX_MIGRATE_COPY_DEPTH: usize = 32;

static ATOMIC_WRITE_SEQ: AtomicU64 = AtomicU64::new(0);
static DEFAULT_DATA_DIR_CACHE: OnceLock<PathBuf> = OnceLock::new();

fn atomic_temp_path(path: &Path) -> PathBuf {
    let seq = ATOMIC_WRITE_SEQ.fetch_add(1, Ordering::Relaxed);
    let mut name = path
        .file_name()
        .map(OsString::from)
        .unwrap_or_else(|| OsString::from("atomic"));
    name.push(format!(".tmp-{}-{seq}", std::process::id()));
    path.with_file_name(name)
}

/// 检测当前进程是否属于 `cargo test` 运行的测试二进制（单元/集成/文档测试），
/// 防止未显式设置 `PAWKIT_DATA_DIR` / `PEEKO_DATA_DIR` 的测试意外读写用户真实的 `%APPDATA%\Pawkit` 数据。
fn is_cargo_test_process() -> bool {
    if cfg!(test) {
        return true;
    }
    std::env::current_exe().ok().is_some_and(|exe| {
        let in_deps = exe
            .parent()
            .and_then(|p| p.file_name())
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.eq_ignore_ascii_case("deps"));
        let in_target = exe.ancestors().any(|a| {
            a.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.eq_ignore_ascii_case("target"))
        });
        in_deps && in_target
    })
}

fn dir_has_any_entry(dir: &Path) -> bool {
    std::fs::read_dir(dir)
        .ok()
        .and_then(|mut it| it.next())
        .is_some()
}

fn copy_dir_recursive_safe(src: &Path, dst: &Path, depth: usize) -> std::io::Result<()> {
    if depth > MAX_MIGRATE_COPY_DEPTH {
        return Err(std::io::Error::other("migration directory nesting exceeded limit"));
    }
    std::fs::create_dir_all(dst)?;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let file_type = entry.file_type()?;
        if file_type.is_symlink() {
            continue;
        }
        let from = entry.path();
        let to = dst.join(entry.file_name());
        if file_type.is_dir() {
            copy_dir_recursive_safe(&from, &to, depth + 1)?;
        } else if file_type.is_file() {
            std::fs::copy(&from, &to)?;
        }
    }
    Ok(())
}

/// 在指定根目录（通常为 `%APPDATA%`）下解析并按需一次性迁移旧目录 `Peeko` → `Pawkit`。
///
/// 迁移策略：
/// 1. 若 `Pawkit` 已存在且非空，直接返回 `Pawkit`；
/// 2. 若 `Peeko` 存在且非空，且 `Pawkit` 不存在或仅为空目录：
///    - 优先尝试同卷原子 `rename(Peeko -> Pawkit)`；
///    - 若因旧目录被资源管理器或杀软占用导致 `rename` 失败，则完整拷贝到同级临时目录后再原子切换为 `Pawkit`；
///    - 若拷贝亦失败（如磁盘已满），清理残余临时目录并回退返回 `Peeko`，绝不丢失用户历史数据；
/// 3. 全新安装直接返回 `Pawkit`。
pub fn resolve_and_migrate_data_dir_in(base_dir: &Path) -> PathBuf {
    let target = base_dir.join(DATA_DIR_NAME);
    let legacy = base_dir.join(LEGACY_DATA_DIR_NAME);

    if target.is_dir() && dir_has_any_entry(&target) {
        return target;
    }
    if !legacy.is_dir() || !dir_has_any_entry(&legacy) {
        return target;
    }

    // 目标若恰好是一个刚建出的空文件夹，先移除以便直接原子改名
    if target.is_dir() && !dir_has_any_entry(&target) {
        let _ = std::fs::remove_dir(&target);
    }

    if !target.exists() && std::fs::rename(&legacy, &target).is_ok() {
        return target;
    }

    // 回退路径：无法直接 rename 时先完整复制到同级暂存目录，校验成功后再原子切入 Pawkit
    let seq = ATOMIC_WRITE_SEQ.fetch_add(1, Ordering::Relaxed);
    let staging = base_dir.join(format!(".pawkit-migrate-{}-{seq}", std::process::id()));
    let _ = std::fs::remove_dir_all(&staging);
    if copy_dir_recursive_safe(&legacy, &staging, 0).is_ok() {
        if target.is_dir() && !dir_has_any_entry(&target) {
            let _ = std::fs::remove_dir(&target);
        }
        if !target.exists() && std::fs::rename(&staging, &target).is_ok() {
            return target;
        }
        let _ = std::fs::remove_dir_all(&staging);
    } else {
        let _ = std::fs::remove_dir_all(&staging);
    }

    // 极端异常下继续使用旧目录，确保零数据丢失
    legacy
}

fn normalize_path_for_prefix(raw: &str) -> String {
    let unified = raw.trim().replace('\\', "/");
    let trimmed = unified.trim_end_matches('/');
    #[cfg(windows)]
    {
        trimmed.to_ascii_lowercase()
    }
    #[cfg(not(windows))]
    {
        trimmed.to_string()
    }
}

/// 若历史持久化路径指向 `legacy_root` 下且对应目标已存在于 `new_root`，则平滑重写至新根目录。
pub fn remap_legacy_data_path_between(
    raw: &str,
    legacy_root: &Path,
    new_root: &Path,
) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let raw_unified = trimmed.replace('\\', "/");
    let raw_norm = normalize_path_for_prefix(&raw_unified);
    let legacy_norm = normalize_path_for_prefix(&legacy_root.to_string_lossy());
    if legacy_norm.is_empty() || !raw_norm.starts_with(&legacy_norm) {
        return None;
    }
    let rest_len = raw_unified.trim_end_matches('/').len();
    let legacy_len = legacy_norm.len();
    if rest_len < legacy_len {
        return None;
    }
    let suffix_raw = raw_unified.get(legacy_len..)?;
    if !suffix_raw.is_empty() && !suffix_raw.starts_with('/') {
        return None;
    }
    let mut candidate = new_root.to_path_buf();
    for seg in suffix_raw.trim_start_matches('/').split('/').filter(|s| !s.is_empty()) {
        candidate.push(seg);
    }
    candidate
        .exists()
        .then(|| candidate.to_string_lossy().into_owned())
}

/// 当当前数据目录为 `Pawkit` 时，将历史落在同级 `Peeko` 下的绝对路径重映射到 `Pawkit`。
pub fn remap_legacy_data_path(raw: &str, active_data_dir: &Path) -> Option<String> {
    let is_pawkit = active_data_dir
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.eq_ignore_ascii_case(DATA_DIR_NAME));
    if !is_pawkit {
        return None;
    }
    let legacy_root = active_data_dir.with_file_name(LEGACY_DATA_DIR_NAME);
    remap_legacy_data_path_between(raw, &legacy_root, active_data_dir)
}

/// 用户数据目录：默认 `%APPDATA%\Pawkit`（升级时自动无感迁移旧 `%APPDATA%\Peeko`），
/// 支持 `PAWKIT_DATA_DIR`（向下兼容 `PAWKIT_CONFIG_DIR` / `PEEKO_DATA_DIR` / `JINBAO_DATA_DIR`）覆盖。
pub fn config_dir() -> PathBuf {
    for key in [
        "PAWKIT_DATA_DIR",
        "PAWKIT_CONFIG_DIR",
        "PEEKO_DATA_DIR",
        "JINBAO_DATA_DIR",
    ] {
        if let Some(custom) = std::env::var_os(key) {
            if !custom.is_empty() {
                return PathBuf::from(custom);
            }
        }
    }
    if is_cargo_test_process() {
        return std::env::temp_dir().join(format!("pawkit-test-sandbox-{}", std::process::id()));
    }
    DEFAULT_DATA_DIR_CACHE
        .get_or_init(|| {
            let base = std::env::var_os("APPDATA")
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
                .unwrap_or_else(std::env::temp_dir);
            resolve_and_migrate_data_dir_in(&base)
        })
        .clone()
}

/// 本地提示音效目录：`%APPDATA%\Pawkit\sounds`。
pub fn sounds_dir() -> PathBuf {
    config_dir().join("sounds")
}

/// 计算指定 UNIX 时间戳所在本地日期的 00:00:00 对应 UNIX 秒数。
pub fn local_midnight_unix(now_unix: i64) -> i64 {
    use chrono::{Local, TimeZone};
    let Some(dt) = Local.timestamp_opt(now_unix, 0).single() else {
        return now_unix.saturating_sub(now_unix.rem_euclid(86_400));
    };
    let date = dt.date_naive();
    date.and_hms_opt(0, 0, 0)
        .and_then(|naive| Local.from_local_datetime(&naive).earliest())
        .map_or_else(
            || now_unix.saturating_sub(now_unix.rem_euclid(86_400)),
            |m| m.timestamp(),
        )
}

/// 崩溃安全的原子落盘：先写临时文件并刷盘，再替换目标文件。
pub fn atomic_write(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    let tmp = atomic_temp_path(path);
    let write_res = (|| -> std::io::Result<()> {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        Ok(())
    })();
    if let Err(e) = write_res {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    match std::fs::rename(&tmp, path) {
        Ok(()) => Ok(()),
        Err(_e) => {
            #[cfg(windows)]
            {
                use std::os::windows::ffi::OsStrExt;
                use windows::core::PCWSTR;
                use windows::Win32::Storage::FileSystem::{
                    MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH,
                };
                let src: Vec<u16> = tmp.as_os_str().encode_wide().chain(Some(0)).collect();
                let dst: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
                let ok = unsafe {
                    MoveFileExW(
                        PCWSTR(src.as_ptr()),
                        PCWSTR(dst.as_ptr()),
                        MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
                    )
                };
                if ok.is_ok() {
                    return Ok(());
                }
            }
            let _ = std::fs::remove_file(&tmp);
            Err(_e)
        }
    }
}

/// 解析 `CODEX_HOME` 环境变量或用户主目录下的 `.codex` 根目录（纯函数，便于单测）。
pub fn resolve_codex_root_from(
    env_val: Option<&str>,
    home_dir: Option<&Path>,
) -> Option<PathBuf> {
    if let Some(trimmed) = env_val.map(str::trim).filter(|s| !s.is_empty()) {
        return Some(PathBuf::from(trimmed));
    }
    home_dir
        .filter(|p| !p.as_os_str().is_empty())
        .map(|p| p.join(".codex"))
}

/// 解析本机 Codex 数据根目录：优先读取非空 `CODEX_HOME`，否则回退到 `USERPROFILE` / `HOME` 下的 `.codex`。
pub fn codex_root_dir() -> Option<PathBuf> {
    let env_val = std::env::var("CODEX_HOME").ok();
    let home_dir = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .filter(|s| !s.is_empty())
        .map(PathBuf::from);
    resolve_codex_root_from(env_val.as_deref(), home_dir.as_deref())
}

/// 解析 `CLAUDE_CONFIG_DIR` 环境变量或用户主目录下的 `.claude/projects` 会话目录（纯函数，便于单测）。
pub fn resolve_claude_projects_dir_from(
    env_val: Option<&str>,
    home_dir: Option<&Path>,
) -> Option<PathBuf> {
    if let Some(trimmed) = env_val.map(str::trim).filter(|s| !s.is_empty()) {
        return Some(PathBuf::from(trimmed).join("projects"));
    }
    home_dir
        .filter(|p| !p.as_os_str().is_empty())
        .map(|p| p.join(".claude").join("projects"))
}

/// 解析本机 Claude Code 会话目录：优先读取非空 `CLAUDE_CONFIG_DIR/projects`，否则回退到 `USERPROFILE` / `HOME` 下的 `.claude/projects`。
pub fn claude_projects_dir() -> Option<PathBuf> {
    let env_val = std::env::var("CLAUDE_CONFIG_DIR").ok();
    let home_dir = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .filter(|s| !s.is_empty())
        .map(PathBuf::from);
    resolve_claude_projects_dir_from(env_val.as_deref(), home_dir.as_deref())
}

/// 解析 `HH:MM` 格式为当天分钟偏移（`0..=1439`），兼容全角冒号 `：` 并拒绝多余分段。
pub fn parse_hhmm(s: &str) -> Option<u16> {
    let mut parts = s.trim().split([':', '：']);
    let h_raw = parts.next()?;
    let m_raw = parts.next()?;
    if parts.next().is_some()
        || h_raw.is_empty()
        || m_raw.is_empty()
        || !h_raw.bytes().all(|b| b.is_ascii_digit())
        || !m_raw.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let h: u16 = h_raw.parse().ok()?;
    let m: u16 = m_raw.parse().ok()?;
    if h < 24 && m < 60 {
        Some(h * 60 + m)
    } else {
        None
    }
}

/// 枚举本机已注册的 Windows WSL 发行版名称（纯只读注册表查询，无子进程）。
pub fn list_registered_wsl_distros() -> Vec<String> {
    #[cfg(windows)]
    unsafe {
        use windows::core::{w, PCWSTR, PWSTR};
        use windows::Win32::System::Registry::{
            RegCloseKey, RegEnumKeyExW, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER,
            KEY_READ, REG_SZ, REG_VALUE_TYPE,
        };

        let mut root = HKEY::default();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Lxss"),
            0,
            KEY_READ,
            &mut root,
        )
        .is_err()
        {
            return Vec::new();
        }
        let mut out = Vec::new();
        let mut idx = 0u32;
        let mut sub_buf = [0u16; 128];
        loop {
            let mut sub_len = sub_buf.len() as u32;
            if RegEnumKeyExW(
                root,
                idx,
                PWSTR(sub_buf.as_mut_ptr()),
                &mut sub_len,
                None,
                PWSTR::null(),
                None,
                None,
            )
            .is_err()
            {
                break;
            }
            idx += 1;
            let mut sub_key = HKEY::default();
            if RegOpenKeyExW(
                root,
                PCWSTR(sub_buf.as_ptr()),
                0,
                KEY_READ,
                &mut sub_key,
            )
            .is_ok()
            {
                let mut val_type = REG_VALUE_TYPE(0);
                let mut data = [0u16; 128];
                let mut cb = (data.len() * 2) as u32;
                if RegQueryValueExW(
                    sub_key,
                    w!("DistributionName"),
                    None,
                    Some(&mut val_type),
                    Some(data.as_mut_ptr() as *mut u8),
                    Some(&mut cb),
                )
                .is_ok()
                    && val_type == REG_SZ
                {
                    let u16_len = (cb as usize / 2).min(data.len());
                    let nul = data[..u16_len].iter().position(|&c| c == 0).unwrap_or(u16_len);
                    let name = String::from_utf16_lossy(&data[..nul]).trim().to_owned();
                    if !name.is_empty() && !out.contains(&name) {
                        out.push(name);
                    }
                }
                let _ = RegCloseKey(sub_key);
            }
        }
        let _ = RegCloseKey(root);
        out
    }
    #[cfg(not(windows))]
    {
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_hhmm_accepts_valid_and_rejects_out_of_range() {
        assert_eq!(parse_hhmm("00:00"), Some(0));
        assert_eq!(parse_hhmm("9:00"), Some(540));
        assert_eq!(parse_hhmm("9:5"), Some(545));
        assert_eq!(parse_hhmm("09:30"), Some(570));
        assert_eq!(parse_hhmm("09：30"), Some(570));
        assert_eq!(parse_hhmm(" 23:59 "), Some(1439));
        assert_eq!(parse_hhmm("12:05"), Some(725));

        assert_eq!(parse_hhmm("09:30:extra"), None);
        assert_eq!(parse_hhmm("09:30:00"), None);
        assert_eq!(parse_hhmm("09：30：00"), None);
        assert_eq!(parse_hhmm("09:30:"), None);
        assert_eq!(parse_hhmm("+09:30"), None);
        assert_eq!(parse_hhmm("24:00"), None);
        assert_eq!(parse_hhmm("12:60"), None);
        assert_eq!(parse_hhmm("-1:10"), None);
        assert_eq!(parse_hhmm("12"), None);
        assert_eq!(parse_hhmm("ab:cd"), None);
        assert_eq!(parse_hhmm(""), None);
    }

    #[test]
    fn atomic_write_creates_and_replaces_file_cleanly() {
        let dir = std::env::temp_dir().join(format!(
            "pawkit-core-atomic-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let target = dir.join("nested").join("sample.json");

        atomic_write(&target, br#"{"v":1}"#).unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), br#"{"v":1}"#);

        atomic_write(&target, br#"{"v":2}"#).unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), br#"{"v":2}"#);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn atomic_write_temp_paths_and_concurrent_same_stem_writes_never_collide() {
        use std::collections::HashSet;

        let dir = std::env::temp_dir().join(format!(
            "pawkit-core-atomic-concurrent-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let json_path = dir.join("foo.json");
        let txt_path = dir.join("foo.txt");

        let t_json_1 = atomic_temp_path(&json_path);
        let t_json_2 = atomic_temp_path(&json_path);
        let t_txt = atomic_temp_path(&txt_path);
        assert_ne!(t_json_1, t_json_2);
        assert_ne!(t_json_1, t_txt);
        assert!(t_json_1
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("foo.json.tmp-"));
        assert!(t_txt
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("foo.txt.tmp-"));

        // 并发生成同一目标文件的临时路径也不得冲突
        let mut temp_handles = Vec::new();
        for _ in 0..4 {
            let p = json_path.clone();
            temp_handles.push(std::thread::spawn(move || {
                (0..64).map(|_| atomic_temp_path(&p)).collect::<Vec<_>>()
            }));
        }
        let mut unique_tmps = HashSet::new();
        for h in temp_handles {
            for tmp in h.join().unwrap() {
                assert!(unique_tmps.insert(tmp));
            }
        }
        assert_eq!(unique_tmps.len(), 256);

        // 并发写入同主干名不同扩展名文件（foo.json 与 foo.txt）不得互相踩踏
        let p_json = json_path.clone();
        let p_txt = txt_path.clone();
        let h_json = std::thread::spawn(move || {
            for i in 0..50 {
                let payload = format!(r#"{{"kind":"json","i":{i}}}"#);
                atomic_write(&p_json, payload.as_bytes()).unwrap();
            }
        });
        let h_txt = std::thread::spawn(move || {
            for i in 0..50 {
                let payload = format!("kind=txt;i={i}");
                atomic_write(&p_txt, payload.as_bytes()).unwrap();
            }
        });
        h_json.join().unwrap();
        h_txt.join().unwrap();

        assert_eq!(
            std::fs::read_to_string(&json_path).unwrap(),
            r#"{"kind":"json","i":49}"#
        );
        assert_eq!(
            std::fs::read_to_string(&txt_path).unwrap(),
            "kind=txt;i=49"
        );
        let leftovers: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().contains(".tmp-"))
            .collect();
        assert!(leftovers.is_empty(), "临时文件残留: {leftovers:?}");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn resolve_codex_root_from_prefers_trimmed_env_and_falls_back_to_home() {
        let home = PathBuf::from("C:/Users/tester");
        assert_eq!(
            resolve_codex_root_from(Some("  D:/custom-codex  "), Some(&home)),
            Some(PathBuf::from("D:/custom-codex"))
        );
        assert_eq!(
            resolve_codex_root_from(Some("   "), Some(&home)),
            Some(home.join(".codex"))
        );
        assert_eq!(
            resolve_codex_root_from(None, Some(&home)),
            Some(home.join(".codex"))
        );
        assert_eq!(resolve_codex_root_from(Some(""), Some(Path::new(""))), None);
        assert_eq!(resolve_codex_root_from(None, None), None);

        assert_eq!(
            resolve_claude_projects_dir_from(Some(" D:/custom-claude "), Some(&home)),
            Some(PathBuf::from("D:/custom-claude").join("projects"))
        );
        assert_eq!(
            resolve_claude_projects_dir_from(None, Some(&home)),
            Some(home.join(".claude").join("projects"))
        );
    }

    #[test]
    fn config_dir_is_sandboxed_in_tests_when_env_unset() {
        let dir = config_dir();
        if std::env::var_os("PAWKIT_DATA_DIR").is_none()
            && std::env::var_os("PEEKO_DATA_DIR").is_none()
            && std::env::var_os("JINBAO_DATA_DIR").is_none()
        {
            let norm = dir.to_string_lossy().to_ascii_lowercase();
            assert!(
                norm.contains("pawkit-test-sandbox-"),
                "测试进程不得回退写入真实 APPDATA\\Pawkit，实际路径为 {dir:?}"
            );
        }
    }

    #[test]
    fn resolve_and_migrate_data_dir_handles_fresh_legacy_empty_target_and_existing_target() {
        let root = std::env::temp_dir().join(format!("pawkit-migrate-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);

        // 1. 全新安装：两者均不存在时返回 Pawkit
        let fresh = root.join("fresh");
        std::fs::create_dir_all(&fresh).unwrap();
        assert_eq!(resolve_and_migrate_data_dir_in(&fresh), fresh.join(DATA_DIR_NAME));

        // 2. 老用户升级：仅存在 Peeko，自动整目录迁移到 Pawkit
        let upgrade = root.join("upgrade");
        let legacy_pet = upgrade.join(LEGACY_DATA_DIR_NAME).join("petpacks").join("siamese.petpack");
        std::fs::create_dir_all(&legacy_pet).unwrap();
        std::fs::write(legacy_pet.join("pet-manifest.json"), r#"{"id":"siamese"}"#).unwrap();
        std::fs::write(upgrade.join(LEGACY_DATA_DIR_NAME).join("settings.json"), r#"{"ok":true}"#).unwrap();

        let migrated = resolve_and_migrate_data_dir_in(&upgrade);
        assert_eq!(migrated, upgrade.join(DATA_DIR_NAME));
        assert!(migrated.join("settings.json").is_file());
        assert!(migrated.join("petpacks").join("siamese.petpack").join("pet-manifest.json").is_file());
        assert!(!upgrade.join(LEGACY_DATA_DIR_NAME).exists());

        // 3. 目标已存在但为空目录时，仍能平滑迁入旧 Peeko 数据
        let empty_dst = root.join("empty_dst");
        std::fs::create_dir_all(empty_dst.join(DATA_DIR_NAME)).unwrap();
        std::fs::create_dir_all(empty_dst.join(LEGACY_DATA_DIR_NAME)).unwrap();
        std::fs::write(empty_dst.join(LEGACY_DATA_DIR_NAME).join("toolbox.json"), "{}").unwrap();
        let migrated2 = resolve_and_migrate_data_dir_in(&empty_dst);
        assert_eq!(migrated2, empty_dst.join(DATA_DIR_NAME));
        assert!(migrated2.join("toolbox.json").is_file());

        // 4. 目标 Pawkit 已存在且非空时，直接保留 Pawkit 不覆盖
        let both = root.join("both");
        std::fs::create_dir_all(both.join(DATA_DIR_NAME)).unwrap();
        std::fs::create_dir_all(both.join(LEGACY_DATA_DIR_NAME)).unwrap();
        std::fs::write(both.join(DATA_DIR_NAME).join("settings.json"), r#"{"ver":"new"}"#).unwrap();
        std::fs::write(both.join(LEGACY_DATA_DIR_NAME).join("settings.json"), r#"{"ver":"old"}"#).unwrap();
        let kept = resolve_and_migrate_data_dir_in(&both);
        assert_eq!(kept, both.join(DATA_DIR_NAME));
        assert_eq!(
            std::fs::read_to_string(kept.join("settings.json")).unwrap(),
            r#"{"ver":"new"}"#
        );

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn remap_legacy_data_path_rewrites_migrated_paths_and_respects_boundaries() {
        let root = std::env::temp_dir().join(format!("pawkit-remap-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let new_root = root.join(DATA_DIR_NAME);
        let legacy_root = root.join(LEGACY_DATA_DIR_NAME);
        let pack_in_new = new_root.join("petpacks").join("siamese-seal-point.petpack");
        std::fs::create_dir_all(&pack_in_new).unwrap();

        let old_pack_str = legacy_root
            .join("petpacks")
            .join("siamese-seal-point.petpack")
            .to_string_lossy()
            .into_owned();
        let remapped = remap_legacy_data_path(&old_pack_str, &new_root);
        assert_eq!(
            remapped.as_deref(),
            Some(pack_in_new.to_string_lossy().as_ref())
        );

        // 边界防护：前缀相似的 PeekoOther 不得误匹配
        let sibling_other = root
            .join("PeekoOther")
            .join("petpacks")
            .join("siamese-seal-point.petpack");
        assert_eq!(
            remap_legacy_data_path(&sibling_other.to_string_lossy(), &new_root),
            None
        );

        // 不存在的目标路径不重映射
        let missing = legacy_root.join("petpacks").join("ghost.petpack");
        assert_eq!(
            remap_legacy_data_path(&missing.to_string_lossy(), &new_root),
            None
        );

        let _ = std::fs::remove_dir_all(&root);
    }
}
