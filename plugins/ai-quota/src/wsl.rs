//! 可选只读 WSL 发行版发现器（仅在用户主动开启 `sync_wsl_usage` 时运行）。
//!
//! 枚举 `HKCU\Software\Microsoft\Windows\CurrentVersion\Lxss` 下的用户发行版（自动跳过 Docker / Rancher），
//! 并返回存在的 `\\wsl.localhost\<distro>\home\*\(.claude|.codex)` 与 `root` 只读目录。

use std::path::PathBuf;

/// 跳过非开发环境的内置容器发行版。
pub fn is_ignored_wsl_distro(name: &str) -> bool {
    let low = name.trim().to_ascii_lowercase();
    low.is_empty()
        || low.starts_with("docker-desktop")
        || low.starts_with("rancher-desktop")
        || low.starts_with("podman-machine")
}

/// 枚举本机已注册的用户 WSL 发行版名称（过滤容器运行时）。
pub fn list_user_wsl_distros() -> Vec<String> {
    pawkit_core::fs_util::list_registered_wsl_distros()
        .into_iter()
        .filter(|name| !is_ignored_wsl_distro(name))
        .collect()
}

/// 枚举 WSL 发行版下已存在的相对数据目录（如 `".codex/sessions"` 或 `".claude/projects"`）。
pub fn discover_wsl_tool_roots(rel_parts: &[&str]) -> Vec<PathBuf> {
    let distros = list_user_wsl_distros();
    let mut roots = Vec::new();
    for distro in distros {
        let base = PathBuf::from(format!(r"\\wsl.localhost\{distro}"));
        let mut homes = Vec::new();
        let root_home = base.join("root");
        if root_home.is_dir() {
            homes.push(root_home);
        }
        let home_dir = base.join("home");
        if let Ok(entries) = std::fs::read_dir(&home_dir) {
            for e in entries.flatten().take(8) {
                let p = e.path();
                if p.is_dir() {
                    homes.push(p);
                }
            }
        }
        for home in homes {
            let mut candidate = home;
            for part in rel_parts {
                candidate.push(part);
            }
            if candidate.is_dir() {
                roots.push(candidate);
            }
        }
    }
    roots
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wsl_distro_filter_skips_container_runtimes() {
        assert!(is_ignored_wsl_distro("docker-desktop"));
        assert!(is_ignored_wsl_distro("docker-desktop-data"));
        assert!(is_ignored_wsl_distro("rancher-desktop-data"));
        assert!(!is_ignored_wsl_distro("Ubuntu-24.04"));
        assert!(!is_ignored_wsl_distro("Debian"));
    }
}
