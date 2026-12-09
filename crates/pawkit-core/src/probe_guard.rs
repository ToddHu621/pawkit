//! 硬件传感器与 2.4G HID 外设探测“写穿熔断护栏”：
//! - 首次探测某个 `(domain, target, method)` 前，以 `sync_all()` 落盘 `probe-pending.json`，
//!   探测返回后立即清空；若探测期间驱动挂死、设备掉线或整机异常重启，下次启动自动将该项
//!   加入 `probe-stops.json` 停止探测，防止反复卡死。
//! - 一旦某设备某协议成功返回过有效读数，即记入 `verified` 列表，后续常规轮询不再写盘（零 I/O 开销），
//!   同时支持 2.4G 外设记住已验证可用的最佳协议，跳过试错。
//! - 设置页可查看已暂停的探测项并一键恢复或清空。

use crate::fs_util::{atomic_write, config_dir};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const PENDING_FILE: &str = "probe-pending.json";
const STATE_FILE: &str = "probe-guard.json";
/// 单次硬件或 HID 探测超过该阈值视为卡死并自动拉黑。
pub const DEFAULT_STUCK_THRESHOLD: Duration = Duration::from_secs(6);

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingProbe {
    pub domain: String,
    pub target: String,
    pub method: String,
    pub display_name: String,
    pub started_unix: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoppedProbe {
    pub domain: String,
    pub target: String,
    pub method: String,
    pub display_name: String,
    pub reason: String,
    pub stopped_unix: i64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct GuardState {
    #[serde(default)]
    stopped: Vec<StoppedProbe>,
    /// 已验证成功且无需再次写穿保护的 `(domain::target::method)` 集合（值记录最近验证时间戳）。
    #[serde(default)]
    verified: BTreeMap<String, i64>,
    /// 设备已验证可用的首选协议映射：`(domain::target) -> method`。
    #[serde(default)]
    preferred: BTreeMap<String, String>,
}

fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

fn triple_key(domain: &str, target: &str, method: &str) -> String {
    format!("{domain}::{target}::{method}")
}

fn pair_key(domain: &str, target: &str) -> String {
    format!("{domain}::{target}")
}

/// 进程级可测试的探测熔断守护实例。
pub struct ProbeGuard {
    dir: PathBuf,
    inner: Mutex<Inner>,
}

struct Inner {
    state: GuardState,
    pending: Vec<PendingProbe>,
    finished: bool,
}

impl ProbeGuard {
    /// 全局单例，持久化于 Pawkit 配置目录。
    pub fn global() -> &'static Self {
        static GLOBAL: OnceLock<ProbeGuard> = OnceLock::new();
        GLOBAL.get_or_init(|| Self::open_in(config_dir()))
    }

    /// 在指定目录打开或初始化熔断护栏（自动将上次未清空的 pending 标记提升为 stopped）。
    pub fn open_in(dir: PathBuf) -> Self {
        let mut state = load_state(&dir.join(STATE_FILE));
        let leftover = load_pending(&dir.join(PENDING_FILE));
        let mut dirty = false;
        if !leftover.is_empty() {
            let now = unix_now();
            for item in leftover {
                push_stopped(
                    &mut state.stopped,
                    StoppedProbe {
                        domain: item.domain,
                        target: item.target,
                        method: item.method,
                        display_name: item.display_name,
                        reason: "上次探测期间程序异常中断，已自动暂停".into(),
                        stopped_unix: now,
                    },
                );
                dirty = true;
            }
            write_pending_through(&dir.join(PENDING_FILE), &[]);
        }
        if dirty {
            save_state(&dir.join(STATE_FILE), &state);
        }
        Self {
            dir,
            inner: Mutex::new(Inner {
                state,
                pending: Vec::new(),
                finished: false,
            }),
        }
    }

    /// 查询该探测组合是否已被熔断暂停。
    pub fn is_stopped(&self, domain: &str, target: &str, method: &str) -> bool {
        self.inner
            .lock()
            .map(|g| {
                g.state.stopped.iter().any(|s| {
                    s.domain == domain && s.target == target && s.method == method
                })
            })
            .unwrap_or(false)
    }

    /// 获取该目标已记住的首选可用协议（若该协议已被熔断则返回 `None`）。
    pub fn preferred_method(&self, domain: &str, target: &str) -> Option<String> {
        let g = self.inner.lock().ok()?;
        let method = g.state.preferred.get(&pair_key(domain, target))?;
        let stopped = g
            .state
            .stopped
            .iter()
            .any(|s| s.domain == domain && s.target == target && s.method == *method);
        (!stopped).then(|| method.clone())
    }

    /// 列出所有当前被熔断暂停的探测项（供设置页展示与恢复）。
    pub fn stopped_entries(&self) -> Vec<StoppedProbe> {
        self.inner
            .lock()
            .map(|g| g.state.stopped.clone())
            .unwrap_or_default()
    }

    /// 恢复单个被暂停的探测项。
    pub fn resume(&self, domain: &str, target: &str, method: &str) -> bool {
        let Ok(mut g) = self.inner.lock() else {
            return false;
        };
        let before = g.state.stopped.len();
        g.state
            .stopped
            .retain(|s| !(s.domain == domain && s.target == target && s.method == method));
        if g.state.stopped.len() != before {
            save_state(&self.dir.join(STATE_FILE), &g.state);
            true
        } else {
            false
        }
    }

    /// 清空全部已暂停的探测项（一键恢复全部硬件/外设探测）。
    pub fn reset_all_stopped(&self) -> usize {
        let Ok(mut g) = self.inner.lock() else {
            return 0;
        };
        let n = g.state.stopped.len();
        if n > 0 {
            g.state.stopped.clear();
            save_state(&self.dir.join(STATE_FILE), &g.state);
        }
        n
    }

    /// 手动标记某探测项因硬件异常/断连需停止。
    pub fn mark_stopped(
        &self,
        domain: &str,
        target: &str,
        method: &str,
        display_name: &str,
        reason: &str,
    ) {
        if let Ok(mut g) = self.inner.lock() {
            push_stopped(
                &mut g.state.stopped,
                StoppedProbe {
                    domain: domain.to_owned(),
                    target: target.to_owned(),
                    method: method.to_owned(),
                    display_name: display_name.to_owned(),
                    reason: reason.to_owned(),
                    stopped_unix: unix_now(),
                },
            );
            let pkey = pair_key(domain, target);
            if g.state.preferred.get(&pkey).is_some_and(|m| m == method) {
                g.state.preferred.remove(&pkey);
            }
            save_state(&self.dir.join(STATE_FILE), &g.state);
        }
    }

    /// 记录该探测项已成功返回有效数据（同时记作该目标的首选方法，后续不再写穿标记）。
    pub fn mark_verified(&self, domain: &str, target: &str, method: &str) {
        if let Ok(mut g) = self.inner.lock() {
            let tkey = triple_key(domain, target, method);
            let pkey = pair_key(domain, target);
            let already_verified = g.state.verified.contains_key(&tkey);
            let already_pref = g.state.preferred.get(&pkey).is_some_and(|m| m == method);
            if !already_verified || !already_pref {
                g.state.verified.insert(tkey, unix_now());
                g.state.preferred.insert(pkey, method.to_owned());
                save_state(&self.dir.join(STATE_FILE), &g.state);
            }
        }
    }

    /// 在写穿护栏保护下执行一次探测：
    /// - 已被熔断或程序正在优雅退出时直接返回 `None`；
    /// - 尚未验证过的组合先写穿落盘 `probe-pending.json`，结束后清空；
    /// - 若单次探测耗时超过 `DEFAULT_STUCK_THRESHOLD` 自动熔断该项，避免持续卡住线程。
    pub fn run_guarded<T>(
        &self,
        domain: &str,
        target: &str,
        method: &str,
        display_name: &str,
        f: impl FnOnce() -> T,
    ) -> Option<T> {
        let should_mark = {
            let Ok(mut g) = self.inner.lock() else {
                return None;
            };
            if g.finished {
                return None;
            }
            if g.state
                .stopped
                .iter()
                .any(|s| s.domain == domain && s.target == target && s.method == method)
            {
                return None;
            }
            let verified = g
                .state
                .verified
                .contains_key(&triple_key(domain, target, method));
            if !verified {
                g.pending.push(PendingProbe {
                    domain: domain.to_owned(),
                    target: target.to_owned(),
                    method: method.to_owned(),
                    display_name: display_name.to_owned(),
                    started_unix: unix_now(),
                });
                write_pending_through(&self.dir.join(PENDING_FILE), &g.pending);
                true
            } else {
                false
            }
        };

        let started = Instant::now();
        let out = f();
        let elapsed = started.elapsed();

        if should_mark {
            if let Ok(mut g) = self.inner.lock() {
                if let Some(pos) = g
                    .pending
                    .iter()
                    .position(|p| p.domain == domain && p.target == target && p.method == method)
                {
                    g.pending.remove(pos);
                }
                write_pending_through(&self.dir.join(PENDING_FILE), &g.pending);
            }
        }

        if elapsed >= DEFAULT_STUCK_THRESHOLD {
            self.mark_stopped(
                domain,
                target,
                method,
                display_name,
                &format!("单次探测耗时 {:.1} 秒，已自动暂停防卡顿", elapsed.as_secs_f32()),
            );
        }

        Some(out)
    }

    /// 优雅退出时清空未完成标记，避免正常关闭程序期间误伤正在进行的首次探测。
    pub fn finish_cleanly(&self) {
        if let Ok(mut g) = self.inner.lock() {
            g.finished = true;
            if !g.pending.is_empty() {
                g.pending.clear();
                write_pending_through(&self.dir.join(PENDING_FILE), &[]);
            }
        }
    }
}

fn push_stopped(list: &mut Vec<StoppedProbe>, entry: StoppedProbe) {
    if let Some(existing) = list.iter_mut().find(|s| {
        s.domain == entry.domain && s.target == entry.target && s.method == entry.method
    }) {
        *existing = entry;
    } else {
        list.push(entry);
    }
}

fn load_state(path: &Path) -> GuardState {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|raw| serde_json::from_str::<GuardState>(&raw).ok())
        .unwrap_or_default()
}

fn save_state(path: &Path, state: &GuardState) {
    if let Ok(raw) = serde_json::to_string_pretty(state) {
        let _ = atomic_write(path, raw.as_bytes());
    }
}

fn load_pending(path: &Path) -> Vec<PendingProbe> {
    std::fs::read_to_string(path)
        .ok()
        .filter(|s| !s.trim().is_empty())
        .and_then(|raw| serde_json::from_str::<Vec<PendingProbe>>(&raw).ok())
        .unwrap_or_default()
}

/// 覆写并强制刷盘（不依赖 rename 缓存），清空时写空数组避免“删除未落盘导致旧标记复活”。
fn write_pending_through(path: &Path, pending: &[PendingProbe]) {
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let payload = if pending.is_empty() {
        "[]".to_owned()
    } else {
        serde_json::to_string(pending).unwrap_or_else(|_| "[]".to_owned())
    };
    if let Ok(mut file) = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(path)
    {
        let _ = file.write_all(payload.as_bytes());
        let _ = file.sync_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_guard_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "pawkit_probe_guard_{tag}_{}_{}",
            std::process::id(),
            unix_now()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn leftover_pending_mark_promotes_to_stopped_on_next_boot_and_can_resume() {
        let dir = temp_guard_dir("crash");
        write_pending_through(
            &dir.join(PENDING_FILE),
            &[PendingProbe {
                domain: "hid".into(),
                target: "vid_046d_pid_c548".into(),
                method: "logitech_hidpp".into(),
                display_name: "罗技接收器".into(),
                started_unix: 100,
            }],
        );

        let guard = ProbeGuard::open_in(dir.clone());
        assert!(guard.is_stopped("hid", "vid_046d_pid_c548", "logitech_hidpp"));
        assert_eq!(guard.stopped_entries().len(), 1);
        // 已被熔断的项不会被再次执行
        let ran = guard.run_guarded(
            "hid",
            "vid_046d_pid_c548",
            "logitech_hidpp",
            "罗技接收器",
            || 42,
        );
        assert_eq!(ran, None);

        // 用户手动恢复后可再次执行并记录首选协议
        assert!(guard.resume("hid", "vid_046d_pid_c548", "logitech_hidpp"));
        assert!(!guard.is_stopped("hid", "vid_046d_pid_c548", "logitech_hidpp"));
        let ran2 = guard.run_guarded(
            "hid",
            "vid_046d_pid_c548",
            "logitech_hidpp",
            "罗技接收器",
            || 99,
        );
        assert_eq!(ran2, Some(99));
        guard.mark_verified("hid", "vid_046d_pid_c548", "logitech_hidpp");
        assert_eq!(
            guard.preferred_method("hid", "vid_046d_pid_c548").as_deref(),
            Some("logitech_hidpp")
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn clean_finish_clears_pending_and_blocks_new_probes() {
        let dir = temp_guard_dir("finish");
        let guard = ProbeGuard::open_in(dir.clone());
        guard.finish_cleanly();
        assert_eq!(
            guard.run_guarded("sensor", "nvml", "nvml", "NVIDIA GPU", || 1),
            None
        );
        assert!(load_pending(&dir.join(PENDING_FILE)).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
