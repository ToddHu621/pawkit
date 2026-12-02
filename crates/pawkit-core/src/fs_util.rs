//! 用户数据目录定位、崩溃安全原子落盘与 `HH:MM` 时间解析。

use std::ffi::OsString;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static ATOMIC_WRITE_SEQ: AtomicU64 = AtomicU64::new(0);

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
/// 防止未显式设置 `PEEKO_DATA_DIR` 的测试意外读写用户真实的 `%APPDATA%\Peeko` 数据。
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

/// 沿用原安装的用户数据目录，升级时可直接读取记录与角色。默认 `%APPDATA%\Peeko`，支持 `PEEKO_DATA_DIR`（兼容 `JINBAO_DATA_DIR`）覆盖。
pub fn config_dir() -> PathBuf {
    for key in ["PEEKO_DATA_DIR", "JINBAO_DATA_DIR"] {
        if let Some(custom) = std::env::var_os(key) {
            if !custom.is_empty() {
                return PathBuf::from(custom);
            }
        }
    }
    if is_cargo_test_process() {
        return std::env::temp_dir().join(format!("pawkit-test-sandbox-{}", std::process::id()));
    }
    if let Some(appdata) = std::env::var_os("APPDATA") {
        return PathBuf::from(appdata).join("Peeko");
    }
    std::env::temp_dir().join("Peeko")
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
        if std::env::var_os("PEEKO_DATA_DIR").is_none()
            && std::env::var_os("JINBAO_DATA_DIR").is_none()
        {
            let norm = dir.to_string_lossy().to_ascii_lowercase();
            assert!(
                norm.contains("pawkit-test-sandbox-"),
                "测试进程不得回退写入真实 APPDATA\\Peeko，实际路径为 {dir:?}"
            );
        }
    }
}
