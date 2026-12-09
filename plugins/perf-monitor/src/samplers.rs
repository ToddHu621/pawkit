//! 原生 Windows 轻量系统性能采集器（零第三方驱动、数据诚实原则：读取不到返回 `None` / 显示 `--`）：
//! - CPU：全处理器组逻辑核数 + `GetSystemTimes` 差值（兼容 >64 核 HEDT / 服务器 CPU）；
//! - 内存：`GlobalMemoryStatusEx`；
//! - GPU：DXGI 过滤虚拟显示适配器 + PDH `\GPU Engine(*)\Utilization Percentage` 与任务管理器同源对齐；
//! - 功耗/温度：动态加载 `nvml.dll`（只读查询 NVIDIA GPU 温度与功耗）+ ACPI 热区 PDH 计数器（可用即显，不可用严格返回 `None`）；
//! - 网络：`GetIfTable2` 过滤回环/隧道/过滤驱动接口计算实时上下行速率；
//! - 磁盘与 Top 进程：仅在性能面板展开时按需采集。

use crate::bridges::MonitorBridgeReader;
use crate::traffic::TrafficTracker;
use crate::{
    DiskDriveItem, GpuEngineItem, PerfMetricKind, PerfSampleDemand, PerfSnapshot, ProcessPerfItem,
    PERF_HISTORY_LEN,
};
use pawkit_core::probe_guard::ProbeGuard;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

fn push_history<T>(buf: &mut Vec<T>, val: T, max_len: usize) {
    if max_len == 0 {
        return;
    }
    if buf.len() >= max_len {
        let excess = buf.len() + 1 - max_len;
        buf.drain(0..excess);
    }
    buf.push(val);
}

fn friendly_gpu_engine_name(raw: &str) -> String {
    let trimmed = raw.trim();
    match trimmed.to_ascii_lowercase().as_str() {
        "3d" => "3D".into(),
        "copy" => "Copy".into(),
        "videodecode" | "video_decode" => "Decode".into(),
        "videoencode" | "video_encode" => "Encode".into(),
        "videoprocessing" | "video_processing" => "Video".into(),
        "compute" | "compute_0" | "compute_1" => "Compute".into(),
        "cuda" => "CUDA".into(),
        "security" => "Sec".into(),
        "vr" => "VR".into(),
        "highpriority3d" => "HP3D".into(),
        "" => "GPU".into(),
        _ => {
            if let Some(rest) = trimmed.strip_prefix("engtype_") {
                friendly_gpu_engine_name(rest)
            } else {
                trimmed.chars().take(8).collect()
            }
        }
    }
}

fn engine_sort_rank(name: &str) -> u8 {
    match name {
        "3D" => 0,
        "Copy" => 1,
        "Decode" => 2,
        "Encode" => 3,
        "Video" => 4,
        "Compute" | "CUDA" => 5,
        _ => 6,
    }
}

/// 聚合 PDH GPU Engine 计数器实例：
/// - 总体峰值占用（与任务管理器「性能 -> GPU」口径一致）
/// - 各引擎类型分项占用（供 CPU/GPU 视图切换后展示引擎柱状图）
/// - 按 PID 聚合的每进程峰值 GPU 占用（零额外系统调用）
pub fn aggregate_gpu_engine_details(
    samples: &[(&str, f64)],
    allowed_luid_tokens: &HashSet<String>,
) -> (Option<f32>, Vec<GpuEngineItem>, HashMap<u32, f32>) {
    let mut per_engine_bucket: HashMap<String, f64> = HashMap::new();
    let mut bucket_label: HashMap<String, String> = HashMap::new();
    let mut per_pid_bucket: HashMap<(u32, String), f64> = HashMap::new();
    let mut saw_any = false;

    for &(instance, val) in samples {
        if !val.is_finite() || val < 0.0 {
            continue;
        }
        let low = instance.to_ascii_lowercase();
        if !allowed_luid_tokens.is_empty()
            && !allowed_luid_tokens.iter().any(|tok| low.contains(tok))
        {
            continue;
        }
        // 实例格式示例：`pid_1234_luid_0x00000000_0x00012345_phys_0_eng_0_engtype_3D`
        let bucket = low
            .split("_luid_")
            .nth(1)
            .unwrap_or(low.as_str())
            .to_owned();
        let eng_raw = instance
            .rsplit_once("_engtype_")
            .or_else(|| instance.rsplit_once("engtype_"))
            .map_or("", |(_, tail)| tail);
        let label = friendly_gpu_engine_name(eng_raw);
        *per_engine_bucket.entry(bucket.clone()).or_insert(0.0) += val;
        bucket_label.entry(bucket.clone()).or_insert(label);

        if let Some(pid_tail) = low.strip_prefix("pid_") {
            if let Some((pid_str, _)) = pid_tail.split_once('_') {
                if let Ok(pid) = pid_str.parse::<u32>() {
                    if pid > 4 {
                        *per_pid_bucket.entry((pid, bucket)).or_insert(0.0) += val;
                    }
                }
            }
        }
        saw_any = true;
    }

    if !saw_any {
        return (None, Vec::new(), HashMap::new());
    }

    let mut peak = 0.0_f64;
    let mut by_label: HashMap<String, f64> = HashMap::new();
    for (bucket, sum) in per_engine_bucket {
        let clamped = sum.clamp(0.0, 100.0);
        peak = peak.max(clamped);
        if let Some(lbl) = bucket_label.get(&bucket) {
            let entry = by_label.entry(lbl.clone()).or_insert(0.0);
            *entry = (*entry).max(clamped);
        }
    }

    let mut engines: Vec<GpuEngineItem> = by_label
        .into_iter()
        .map(|(name, pct)| GpuEngineItem {
            name,
            pct: pct as f32,
        })
        .collect();
    engines.sort_by(|a, b| {
        engine_sort_rank(&a.name)
            .cmp(&engine_sort_rank(&b.name))
            .then_with(|| b.pct.total_cmp(&a.pct))
            .then_with(|| a.name.cmp(&b.name))
    });
    engines.truncate(6);

    let mut per_pid: HashMap<u32, f32> = HashMap::new();
    for ((pid, _), sum) in per_pid_bucket {
        let pct = sum.clamp(0.0, 100.0) as f32;
        let entry = per_pid.entry(pid).or_insert(0.0);
        if pct > *entry {
            *entry = pct;
        }
    }

    (Some(peak as f32), engines, per_pid)
}

/// 聚合 PDH GPU Engine 计数器实例（按引擎类型累加并取各物理 GPU 引擎桶峰值，与任务管理器「性能 -> GPU」口径一致）。
pub fn aggregate_gpu_engine_samples(
    samples: &[(&str, f64)],
    allowed_luid_tokens: &HashSet<String>,
) -> Option<f32> {
    aggregate_gpu_engine_details(samples, allowed_luid_tokens).0
}

/// 聚合 `\GPU Adapter Memory(*)\Dedicated Usage` 计数器（字节 -> MiB），优先匹配主物理显卡 LUID。
pub(crate) fn aggregate_gpu_vram_used_mb(
    samples: &[(&str, f64)],
    primary_luid: Option<&str>,
    allowed_luid_tokens: &HashSet<String>,
) -> Option<f32> {
    let mut primary_max: Option<f64> = None;
    let mut any_max: Option<f64> = None;
    for &(instance, bytes) in samples {
        if !bytes.is_finite() || bytes < 0.0 {
            continue;
        }
        let low = instance.to_ascii_lowercase();
        if !allowed_luid_tokens.is_empty()
            && !allowed_luid_tokens.iter().any(|tok| low.contains(tok))
        {
            continue;
        }
        any_max = Some(any_max.map_or(bytes, |m| m.max(bytes)));
        if let Some(pl) = primary_luid {
            if low.contains(pl) {
                primary_max = Some(primary_max.map_or(bytes, |m| m.max(bytes)));
            }
        }
    }
    primary_max
        .or(any_max)
        .map(|b| (b / (1024.0 * 1024.0)) as f32)
}

pub(crate) fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

/// 根据两个时间点的 `(idle, kernel, user)` 100ns 计数计算真实 CPU 忙碌占比（`0.0..=100.0`）。
/// 注意 Windows `GetSystemTimes` 返回的 `kernel` 包含 `idle`，因此 `total = kernel + user`, `busy = total - idle`。
pub fn compute_cpu_busy_pct(prev: (u64, u64, u64), curr: (u64, u64, u64)) -> Option<f32> {
    let d_idle = curr.0.checked_sub(prev.0)?;
    let d_kernel = curr.1.checked_sub(prev.1)?;
    let d_user = curr.2.checked_sub(prev.2)?;
    let total = d_kernel.saturating_add(d_user);
    if total == 0 {
        return None;
    }
    let busy = total.saturating_sub(d_idle);
    let pct = (busy as f64 / total as f64) * 100.0;
    Some(pct.clamp(0.0, 100.0) as f32)
}

/// 过滤 Windows 虚拟显示驱动 / 软件光栅化适配器，避免将无意义虚拟显卡或重复枚举计入 GPU 占用。
pub fn is_virtual_display_adapter(name: &str, is_software_flag: bool) -> bool {
    if is_software_flag {
        return true;
    }
    let low = name.trim().to_ascii_lowercase();
    low.is_empty()
        || low.contains("microsoft basic render")
        || low.contains("indirect display")
        || low.contains("virtual display")
        || low.contains("parsec virtual")
        || low.contains("iddsample")
        || low.contains("meta virtual")
        || low.contains("remote display")
        || low.contains("citrix indirect")
        || low.contains("luminoncore")
}

/// 根据字节增量与采样耗时计算合法网络吞吐率（字节/秒）。
pub fn compute_rate_bps(prev_bytes: u64, curr_bytes: u64, elapsed_secs: f64) -> Option<f64> {
    if !elapsed_secs.is_finite() || elapsed_secs <= 0.05 {
        return None;
    }
    let delta = curr_bytes.checked_sub(prev_bytes)?;
    Some((delta as f64 / elapsed_secs).max(0.0))
}

/// 按 CPU 占比降序（同 CPU 再按内存降序）截取前 N 个有效活跃进程。
pub fn rank_top_processes(mut list: Vec<ProcessPerfItem>, limit: usize) -> Vec<ProcessPerfItem> {
    list.retain(|p| p.pid > 4 && !p.name.trim().is_empty());
    list.sort_by(|a, b| {
        b.cpu_pct
            .total_cmp(&a.cpu_pct)
            .then_with(|| b.mem_mb.total_cmp(&a.mem_mb))
            .then_with(|| a.pid.cmp(&b.pid))
    });
    list.truncate(limit);
    list
}

/// 按可执行文件名归并多进程应用（如多标签浏览器 / IDE），并保留 CPU / 内存 / GPU 三维度的头部候选集，
/// 便于 UI 瞬时切换排序维度而不丢失高内存或高 GPU 应用。
pub fn group_processes_for_panel(
    list: Vec<ProcessPerfItem>,
    limit: usize,
) -> Vec<ProcessPerfItem> {
    struct GroupAcc {
        best_pid: u32,
        best_score: f32,
        display_name: String,
        cpu_pct: f32,
        mem_mb: f32,
        gpu_pct: Option<f32>,
        count: u16,
    }
    let mut grouped: HashMap<String, GroupAcc> = HashMap::new();
    for p in list {
        let trimmed = p.name.trim();
        if p.pid <= 4 || trimmed.is_empty() {
            continue;
        }
        let key = trimmed.to_ascii_lowercase();
        let score = p.cpu_pct * 10.0 + p.gpu_pct.unwrap_or(0.0) * 5.0 + p.mem_mb * 0.01;
        let inst = p.instance_count.max(1);
        grouped
            .entry(key)
            .and_modify(|acc| {
                acc.cpu_pct = (acc.cpu_pct + p.cpu_pct).clamp(0.0, 100.0);
                acc.mem_mb += p.mem_mb;
                if let Some(g) = p.gpu_pct {
                    acc.gpu_pct = Some((acc.gpu_pct.unwrap_or(0.0) + g).clamp(0.0, 100.0));
                }
                acc.count = acc.count.saturating_add(inst);
                if score > acc.best_score {
                    acc.best_score = score;
                    acc.best_pid = p.pid;
                    acc.display_name = trimmed.to_owned();
                }
            })
            .or_insert(GroupAcc {
                best_pid: p.pid,
                best_score: score,
                display_name: trimmed.to_owned(),
                cpu_pct: p.cpu_pct.clamp(0.0, 100.0),
                mem_mb: p.mem_mb,
                gpu_pct: p.gpu_pct.map(|g| g.clamp(0.0, 100.0)),
                count: inst,
            });
    }

    let all: Vec<ProcessPerfItem> = grouped
        .into_values()
        .map(|g| ProcessPerfItem {
            pid: g.best_pid,
            name: g.display_name,
            cpu_pct: g.cpu_pct,
            mem_mb: g.mem_mb,
            gpu_pct: g.gpu_pct,
            instance_count: g.count,
        })
        .collect();

    if all.len() <= limit {
        return rank_top_processes(all, limit);
    }

    let mut keep_keys: HashSet<String> = HashSet::new();
    let take_top = |items: &[ProcessPerfItem],
                    cmp: fn(&ProcessPerfItem, &ProcessPerfItem) -> std::cmp::Ordering,
                    n: usize,
                    out: &mut HashSet<String>| {
        let mut idx: Vec<usize> = (0..items.len()).collect();
        idx.sort_by(|&a, &b| cmp(&items[a], &items[b]));
        for i in idx.into_iter().take(n) {
            out.insert(items[i].name.to_ascii_lowercase());
        }
    };
    take_top(
        &all,
        |a, b| b.cpu_pct.total_cmp(&a.cpu_pct).then_with(|| b.mem_mb.total_cmp(&a.mem_mb)),
        8,
        &mut keep_keys,
    );
    take_top(
        &all,
        |a, b| b.mem_mb.total_cmp(&a.mem_mb).then_with(|| b.cpu_pct.total_cmp(&a.cpu_pct)),
        8,
        &mut keep_keys,
    );
    take_top(
        &all,
        |a, b| {
            b.gpu_pct
                .unwrap_or(-1.0)
                .total_cmp(&a.gpu_pct.unwrap_or(-1.0))
                .then_with(|| b.cpu_pct.total_cmp(&a.cpu_pct))
        },
        6,
        &mut keep_keys,
    );

    let filtered: Vec<ProcessPerfItem> = all
        .into_iter()
        .filter(|p| keep_keys.contains(&p.name.to_ascii_lowercase()))
        .collect();
    rank_top_processes(filtered, limit)
}

#[derive(Default)]
pub(crate) struct NativeSampler {
    prev_cpu: Option<(u64, u64, u64)>,
    prev_per_core: Vec<(u64, u64, u64)>,
    prev_net: Option<(u64, u64, Instant)>,
    prev_procs: HashMap<u32, (u64, Instant)>,
    cpu_history: Vec<f32>,
    gpu_history: Vec<f32>,
    net_down_history: Vec<f64>,
    net_up_history: Vec<f64>,
    power_history: Vec<f32>,
    logical_cpus: u32,
    bridges: MonitorBridgeReader,
    traffic: TrafficTracker,
    #[cfg(windows)]
    win: win_impl::WinSamplerState,
}

impl NativeSampler {
    pub fn reset_baselines(&mut self) {
        self.prev_cpu = None;
        self.prev_per_core.clear();
        self.prev_net = None;
        self.prev_procs.clear();
        self.cpu_history.clear();
        self.gpu_history.clear();
        self.net_down_history.clear();
        self.net_up_history.clear();
        self.power_history.clear();
        self.bridges.reset();
        self.traffic.reset();
        #[cfg(windows)]
        self.win.reset();
    }

    pub fn sample(
        &mut self,
        demand: &PerfSampleDemand,
        prev: &PerfSnapshot,
        on_async_ready: &Arc<dyn Fn() + Send + Sync>,
    ) -> PerfSnapshot {
        let mut snap = prev.clone();
        snap.updated_unix = unix_now();

        let need_cpu = demand.wants(PerfMetricKind::Cpu);
        let need_ram = demand.wants(PerfMetricKind::Ram);
        let need_gpu = demand.wants(PerfMetricKind::Gpu);
        let need_temp = demand.wants(PerfMetricKind::Temp);
        let need_power = demand.wants(PerfMetricKind::Power);
        let need_net = demand.wants(PerfMetricKind::Net);
        let need_panel_extras = demand.panel_open;

        #[cfg(windows)]
        {
            if self.logical_cpus == 0 {
                self.logical_cpus = win_impl::active_logical_processor_count();
            }
            snap.cpu_cores = self.logical_cpus;

            if need_cpu {
                if let Some(curr) = win_impl::read_system_times() {
                    if let Some(prev_t) = self.prev_cpu {
                        if let Some(pct) = compute_cpu_busy_pct(prev_t, curr) {
                            snap.cpu_pct = Some(pct);
                            push_history(&mut self.cpu_history, pct, PERF_HISTORY_LEN);
                        }
                    }
                    self.prev_cpu = Some(curr);
                }
                if need_panel_extras {
                    snap.cpu_history = self.cpu_history.clone();
                    if let Some(curr_cores) = win_impl::read_per_core_times(self.logical_cpus) {
                        if self.prev_per_core.len() == curr_cores.len() {
                            snap.per_core_pct = self
                                .prev_per_core
                                .iter()
                                .zip(curr_cores.iter())
                                .map(|(&old, &cur)| {
                                    compute_cpu_busy_pct(old, cur).unwrap_or(0.0)
                                })
                                .collect();
                        }
                        self.prev_per_core = curr_cores;
                    }
                } else {
                    self.prev_per_core.clear();
                    snap.per_core_pct.clear();
                    snap.cpu_history.clear();
                }
            }

            if need_ram {
                if let Some(mem) = win_impl::read_memory_details() {
                    snap.ram_used_gb = Some(mem.used_gb);
                    snap.ram_total_gb = Some(mem.total_gb);
                    snap.ram_pct = Some(mem.pct);
                    snap.ram_cached_gb = mem.cached_gb;
                    snap.ram_commit_used_gb = mem.commit_used_gb;
                    snap.ram_commit_limit_gb = mem.commit_limit_gb;
                }
            }

            let mut per_pid_gpu: HashMap<u32, f32> = HashMap::new();
            if need_gpu {
                let gpu_sample = self.win.sample_gpu_full(need_panel_extras);
                snap.gpu_pct = gpu_sample.pct;
                if let Some(pct) = gpu_sample.pct {
                    push_history(&mut self.gpu_history, pct, PERF_HISTORY_LEN);
                }
                if gpu_sample.name.is_some() {
                    snap.gpu_name = gpu_sample.name;
                }
                if need_panel_extras {
                    snap.gpu_history = self.gpu_history.clone();
                    snap.gpu_vram_used_mb = gpu_sample.vram_used_mb;
                    snap.gpu_vram_total_mb = gpu_sample.vram_total_mb;
                    snap.gpu_engines = gpu_sample.engines;
                    per_pid_gpu = gpu_sample.per_pid_gpu;
                } else {
                    snap.gpu_history.clear();
                    snap.gpu_engines.clear();
                }
            }

            if need_temp || need_power {
                // 双显卡笔记本独显完全空闲时不主动调用 NVML，避免唤醒已深度休眠的独立显卡。
                let skip_sleeping_dgpu = self.win.is_hybrid_gpu()
                    && snap.gpu_pct.is_some_and(|p| p < 0.5);
                let (nv_temp, nv_power, nv_vram) = if skip_sleeping_dgpu {
                    (None, None, None)
                } else {
                    self.win.sample_nvml()
                };
                if need_panel_extras && snap.gpu_vram_used_mb.is_none() {
                    if let Some((used_mb, total_mb)) = nv_vram {
                        snap.gpu_vram_used_mb = Some(used_mb);
                        if snap.gpu_vram_total_mb.is_none() {
                            snap.gpu_vram_total_mb = Some(total_mb);
                        }
                    }
                }
                // 优先尝试零驱动 HWiNFO 共享内存 / LibreHardwareMonitor 桥接，读取精准 CPU 封装温度与功耗。
                let bridge = self.bridges.read_cpu();
                if need_temp {
                    snap.gpu_temp_c = nv_temp;
                    if let Some(bt) = bridge.temp_c {
                        snap.cpu_temp_c = Some(bt);
                        snap.cpu_temp_source =
                            bridge.source.map(|s| s.label().to_owned());
                    } else {
                        let acpi = self.win.sample_acpi_temp();
                        snap.cpu_temp_c = acpi;
                        snap.cpu_temp_source = acpi.map(|_| "ACPI".to_owned());
                    }
                }
                if need_power {
                    snap.gpu_power_w = nv_power;
                    // 若桥接与系统均不暴露只读 CPU 功耗接口，诚实保持 None（界面展示 `--`）
                    snap.cpu_power_w = bridge.power_w;
                    if let Some(pw) = snap.best_power_w() {
                        push_history(&mut self.power_history, pw, PERF_HISTORY_LEN);
                    }
                    if need_panel_extras {
                        snap.power_history = self.power_history.clone();
                    } else {
                        snap.power_history.clear();
                    }
                }
            }

            if need_net {
                let now = Instant::now();
                if let Some((rx, tx)) = win_impl::read_net_totals() {
                    if let Some((prev_rx, prev_tx, prev_at)) = self.prev_net {
                        let dt = now.saturating_duration_since(prev_at).as_secs_f64();
                        snap.net_down_bps = compute_rate_bps(prev_rx, rx, dt);
                        snap.net_up_bps = compute_rate_bps(prev_tx, tx, dt);
                        if let Some(dn) = snap.net_down_bps {
                            push_history(&mut self.net_down_history, dn, PERF_HISTORY_LEN);
                        }
                        if let Some(up) = snap.net_up_bps {
                            push_history(&mut self.net_up_history, up, PERF_HISTORY_LEN);
                        }
                    }
                    self.prev_net = Some((rx, tx, now));
                }
                if need_panel_extras {
                    snap.net_down_history = self.net_down_history.clone();
                    snap.net_up_history = self.net_up_history.clone();
                } else {
                    snap.net_down_history.clear();
                    snap.net_up_history.clear();
                }
            }

            if need_panel_extras {
                if let Some(totals) = self
                    .traffic
                    .sample(demand.traffic_period_days, on_async_ready)
                {
                    snap.net_period_days = totals.period_days;
                    snap.net_period_down_bytes = Some(totals.down_bytes);
                    snap.net_period_up_bytes = Some(totals.up_bytes);
                }
                let disks = win_impl::read_fixed_disks();
                if let Some(sys) = disks.first() {
                    snap.disk_used_pct = Some(sys.used_pct);
                    snap.disk_free_gb = Some(sys.free_gb);
                    snap.disk_total_gb = Some(sys.total_gb);
                } else if let Some((used_pct, free_gb, total_gb)) = win_impl::read_system_disk() {
                    snap.disk_used_pct = Some(used_pct);
                    snap.disk_free_gb = Some(free_gb);
                    snap.disk_total_gb = Some(total_gb);
                }
                snap.disks = disks;
                let (read_bps, write_bps, busy_pct) = self.win.sample_disk_activity();
                snap.disk_read_bps = read_bps;
                snap.disk_write_bps = write_bps;
                snap.disk_busy_pct = busy_pct;

                snap.top_processes = win_impl::sample_top_processes(
                    &mut self.prev_procs,
                    self.logical_cpus,
                    &per_pid_gpu,
                    18,
                );
            } else {
                // 收起态不保留/不轮询进程表与磁盘活动计数器，节省内存与句柄开销
                self.prev_procs.clear();
                self.win.rest_panel_extras();
                snap.top_processes.clear();
                snap.disks.clear();
                snap.disk_read_bps = None;
                snap.disk_write_bps = None;
                snap.disk_busy_pct = None;
            }
        }

        #[cfg(not(windows))]
        {
            let _ = (
                need_cpu,
                need_ram,
                need_gpu,
                need_temp,
                need_power,
                need_net,
                need_panel_extras,
                on_async_ready,
            );
        }

        snap
    }
}

#[cfg(windows)]
mod win_impl {
    use super::*;
    use std::ffi::{c_char, c_int, c_uint, c_void};
    use windows::core::{PCSTR, PCWSTR};
    use windows::Win32::Foundation::{CloseHandle, FreeLibrary, FILETIME, HMODULE};
    use windows::Win32::Graphics::Dxgi::{
        CreateDXGIFactory1, IDXGIAdapter1, IDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE,
    };
    use windows::Win32::NetworkManagement::IpHelper::{
        FreeMibTable, GetIfTable2, IF_TYPE_SOFTWARE_LOOPBACK, IF_TYPE_TUNNEL, MIB_IF_TABLE2,
    };
    use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
    use windows::Win32::Storage::FileSystem::{
        GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDriveStringsW,
    };
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };
    use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
    use windows::Win32::System::Performance::{
        PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterArrayW,
        PdhGetFormattedCounterValue, PdhOpenQueryW, PDH_FMT_COUNTERVALUE,
        PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE, PDH_MORE_DATA,
    };
    use windows::Win32::System::ProcessStatus::{
        K32GetPerformanceInfo, K32GetProcessMemoryInfo, PERFORMANCE_INFORMATION,
        PROCESS_MEMORY_COUNTERS,
    };
    use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    use windows::Win32::System::Threading::{
        GetActiveProcessorCount, GetProcessTimes, GetSystemTimes, OpenProcess,
        PROCESS_QUERY_LIMITED_INFORMATION,
    };

    const ALL_PROCESSOR_GROUPS: u16 = 0xFFFF;

    #[inline]
    fn ft_to_u64(ft: FILETIME) -> u64 {
        ((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64)
    }

    pub(super) fn active_logical_processor_count() -> u32 {
        let count = unsafe { GetActiveProcessorCount(ALL_PROCESSOR_GROUPS) };
        if count > 0 {
            count
        } else {
            std::thread::available_parallelism()
                .map(|n| n.get() as u32)
                .unwrap_or(1)
        }
    }

    pub(super) fn read_system_times() -> Option<(u64, u64, u64)> {
        let mut idle = FILETIME::default();
        let mut kernel = FILETIME::default();
        let mut user = FILETIME::default();
        unsafe {
            GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)).ok()?;
        }
        Some((ft_to_u64(idle), ft_to_u64(kernel), ft_to_u64(user)))
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct SystemProcessorPerformanceInfo {
        idle_time: i64,
        kernel_time: i64,
        user_time: i64,
        dpc_time: i64,
        interrupt_time: i64,
        interrupt_count: u32,
        _pad: u32,
    }

    type FnNtQuerySystemInformation =
        unsafe extern "system" fn(u32, *mut c_void, u32, *mut u32) -> i32;

    /// 读取各逻辑核心的 `(idle, kernel, user)` 100ns 计数（`SystemProcessorPerformanceInformation = 8`）。
    pub(super) fn read_per_core_times(expected_cores: u32) -> Option<Vec<(u64, u64, u64)>> {
        const SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION: u32 = 8;
        let cap = (expected_cores as usize).clamp(1, 256);
        let mut buf = vec![SystemProcessorPerformanceInfo::default(); cap];
        let mut ret_len = 0u32;
        let ntdll: Vec<u16> = "ntdll.dll\0".encode_utf16().collect();
        unsafe {
            let hmod = LoadLibraryW(PCWSTR(ntdll.as_ptr())).ok()?;
            let sym = GetProcAddress(hmod, PCSTR(c"NtQuerySystemInformation".as_ptr().cast()));
            let Some(sym) = sym else {
                let _ = FreeLibrary(hmod);
                return None;
            };
            let func: FnNtQuerySystemInformation = std::mem::transmute(sym as *const ());
            let byte_len = (buf.len() * std::mem::size_of::<SystemProcessorPerformanceInfo>()) as u32;
            let status = func(
                SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION,
                buf.as_mut_ptr().cast(),
                byte_len,
                &mut ret_len,
            );
            let _ = FreeLibrary(hmod);
            if status < 0 || ret_len == 0 {
                return None;
            }
            let count = (ret_len as usize / std::mem::size_of::<SystemProcessorPerformanceInfo>())
                .min(buf.len());
            Some(
                buf[..count]
                    .iter()
                    .map(|p| {
                        (
                            p.idle_time.max(0) as u64,
                            p.kernel_time.max(0) as u64,
                            p.user_time.max(0) as u64,
                        )
                    })
                    .collect(),
            )
        }
    }

    pub(super) struct MemoryDetails {
        pub used_gb: f32,
        pub total_gb: f32,
        pub pct: f32,
        pub cached_gb: Option<f32>,
        pub commit_used_gb: Option<f32>,
        pub commit_limit_gb: Option<f32>,
    }

    pub(super) fn read_memory_details() -> Option<MemoryDetails> {
        let mut st = MEMORYSTATUSEX {
            dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
            ..Default::default()
        };
        unsafe { GlobalMemoryStatusEx(&mut st).ok()? };
        if st.ullTotalPhys == 0 {
            return None;
        }
        let total = st.ullTotalPhys as f64;
        let used = st.ullTotalPhys.saturating_sub(st.ullAvailPhys) as f64;
        let gib = 1024.0 * 1024.0 * 1024.0;
        let pct = ((used / total) * 100.0).clamp(0.0, 100.0) as f32;

        let mut cached_gb = None;
        let mut commit_used_gb = if st.ullTotalPageFile > 0 {
            Some((st.ullTotalPageFile.saturating_sub(st.ullAvailPageFile) as f64 / gib) as f32)
        } else {
            None
        };
        let mut commit_limit_gb = if st.ullTotalPageFile > 0 {
            Some((st.ullTotalPageFile as f64 / gib) as f32)
        } else {
            None
        };

        let mut pi = PERFORMANCE_INFORMATION {
            cb: std::mem::size_of::<PERFORMANCE_INFORMATION>() as u32,
            ..Default::default()
        };
        let pi_ok = unsafe {
            K32GetPerformanceInfo(&mut pi, std::mem::size_of::<PERFORMANCE_INFORMATION>() as u32)
                .as_bool()
        };
        if pi_ok && pi.PageSize > 0 {
            let page_sz = pi.PageSize as f64;
            if pi.SystemCache > 0 {
                cached_gb = Some(((pi.SystemCache as f64 * page_sz) / gib) as f32);
            }
            if pi.CommitLimit > 0 {
                commit_used_gb = Some(((pi.CommitTotal as f64 * page_sz) / gib) as f32);
                commit_limit_gb = Some(((pi.CommitLimit as f64 * page_sz) / gib) as f32);
            }
        }

        Some(MemoryDetails {
            used_gb: (used / gib) as f32,
            total_gb: (total / gib) as f32,
            pct,
            cached_gb,
            commit_used_gb,
            commit_limit_gb,
        })
    }

    pub(super) fn read_net_totals() -> Option<(u64, u64)> {
        let mut table_ptr: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
        let status = unsafe { GetIfTable2(&mut table_ptr) };
        if status.0 != 0 || table_ptr.is_null() {
            return None;
        }
        let (mut rx, mut tx) = (0u64, 0u64);
        unsafe {
            let count = (*table_ptr).NumEntries as usize;
            let rows = std::slice::from_raw_parts((*table_ptr).Table.as_ptr(), count);
            for row in rows {
                if row.OperStatus != IfOperStatusUp {
                    continue;
                }
                if row.Type == IF_TYPE_SOFTWARE_LOOPBACK || row.Type == IF_TYPE_TUNNEL {
                    continue;
                }
                // 跳过 NDIS Filter 虚拟叠层接口避免流量双倍统计（bit 2 = FilterInterface）
                if (row.InterfaceAndOperStatusFlags._bitfield & 0x04) != 0 {
                    continue;
                }
                rx = rx.saturating_add(row.InOctets);
                tx = tx.saturating_add(row.OutOctets);
            }
            FreeMibTable(table_ptr as *const c_void);
        }
        Some((rx, tx))
    }

    pub(super) fn read_system_disk() -> Option<(f32, f32, f32)> {
        let drive = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
        let root: Vec<u16> = format!("{}\\\0", drive.trim_end_matches('\\'))
            .encode_utf16()
            .collect();
        let mut free_avail = 0u64;
        let mut total = 0u64;
        let mut total_free = 0u64;
        unsafe {
            GetDiskFreeSpaceExW(
                PCWSTR(root.as_ptr()),
                Some(&mut free_avail),
                Some(&mut total),
                Some(&mut total_free),
            )
            .ok()?;
        }
        if total == 0 {
            return None;
        }
        let gib = 1024.0 * 1024.0 * 1024.0;
        let used = total.saturating_sub(total_free);
        let pct = ((used as f64 / total as f64) * 100.0).clamp(0.0, 100.0) as f32;
        Some((pct, (total_free as f64 / gib) as f32, (total as f64 / gib) as f32))
    }

    /// 枚举全部本地固定硬盘分区（不含 U 盘 / 网络盘 / 光驱），系统盘排在首位。
    pub(super) fn read_fixed_disks() -> Vec<DiskDriveItem> {
        const DRIVE_FIXED: u32 = 3;
        let mut buf = [0u16; 256];
        let len = unsafe { GetLogicalDriveStringsW(Some(&mut buf)) } as usize;
        if len == 0 || len > buf.len() {
            return Vec::new();
        }
        let sys_letter = std::env::var("SystemDrive")
            .unwrap_or_else(|_| "C:".into())
            .chars()
            .next()
            .map(|c| c.to_ascii_uppercase())
            .unwrap_or('C');
        let gib = 1024.0 * 1024.0 * 1024.0;
        let mut out = Vec::new();
        for slice in buf[..len].split(|&c| c == 0) {
            if slice.is_empty() {
                continue;
            }
            let mut root_w: Vec<u16> = slice.to_vec();
            root_w.push(0);
            let kind = unsafe { GetDriveTypeW(PCWSTR(root_w.as_ptr())) };
            if kind != DRIVE_FIXED {
                continue;
            }
            let mut free_avail = 0u64;
            let mut total = 0u64;
            let mut total_free = 0u64;
            let ok = unsafe {
                GetDiskFreeSpaceExW(
                    PCWSTR(root_w.as_ptr()),
                    Some(&mut free_avail),
                    Some(&mut total),
                    Some(&mut total_free),
                )
                .is_ok()
            };
            if !ok || total == 0 {
                continue;
            }
            let s = String::from_utf16_lossy(slice);
            let letter = s
                .chars()
                .next()
                .map(|c| c.to_ascii_uppercase().to_string())
                .unwrap_or_else(|| "C".into());
            let used = total.saturating_sub(total_free);
            let used_pct = ((used as f64 / total as f64) * 100.0).clamp(0.0, 100.0) as f32;
            out.push(DiskDriveItem {
                letter,
                used_pct,
                free_gb: (total_free as f64 / gib) as f32,
                total_gb: (total as f64 / gib) as f32,
            });
        }
        out.sort_by(|a, b| {
            let a_sys = a.letter.starts_with(sys_letter);
            let b_sys = b.letter.starts_with(sys_letter);
            b_sys.cmp(&a_sys).then_with(|| a.letter.cmp(&b.letter))
        });
        out
    }

    pub(super) fn sample_top_processes(
        prev_map: &mut HashMap<u32, (u64, Instant)>,
        logical_cpus: u32,
        per_pid_gpu: &HashMap<u32, f32>,
        limit: usize,
    ) -> Vec<ProcessPerfItem> {
        let Ok(snap) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else {
            return Vec::new();
        };
        let now = Instant::now();
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        let cpus = logical_cpus.max(1) as f64;
        let gpu_readable = !per_pid_gpu.is_empty();

        unsafe {
            let mut pe = PROCESSENTRY32W {
                dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
                ..Default::default()
            };
            if Process32FirstW(snap, &mut pe).is_ok() {
                loop {
                    let pid = pe.th32ProcessID;
                    if pid > 4 {
                        seen.insert(pid);
                        let end = pe
                            .szExeFile
                            .iter()
                            .position(|&c| c == 0)
                            .unwrap_or(pe.szExeFile.len());
                        let name = String::from_utf16_lossy(&pe.szExeFile[..end]);
                        if let Ok(proc_h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid)
                        {
                            let mut creation = FILETIME::default();
                            let mut exit = FILETIME::default();
                            let mut kernel = FILETIME::default();
                            let mut user = FILETIME::default();
                            let cpu_pct = if GetProcessTimes(
                                proc_h,
                                &mut creation,
                                &mut exit,
                                &mut kernel,
                                &mut user,
                            )
                            .is_ok()
                            {
                                let total_100ns = ft_to_u64(kernel).saturating_add(ft_to_u64(user));
                                let pct = prev_map
                                    .get(&pid)
                                    .and_then(|&(old_100ns, old_at)| {
                                        let dt_100ns =
                                            now.saturating_duration_since(old_at).as_secs_f64()
                                                * 10_000_000.0;
                                        if dt_100ns < 500_000.0 {
                                            return None;
                                        }
                                        let d = total_100ns.checked_sub(old_100ns)?;
                                        Some(
                                            ((d as f64 / (dt_100ns * cpus)) * 100.0)
                                                .clamp(0.0, 100.0)
                                                as f32,
                                        )
                                    })
                                    .unwrap_or(0.0);
                                prev_map.insert(pid, (total_100ns, now));
                                pct
                            } else {
                                0.0
                            };

                            let mut mem = PROCESS_MEMORY_COUNTERS {
                                cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
                                ..Default::default()
                            };
                            let mem_mb = if K32GetProcessMemoryInfo(
                                proc_h,
                                &mut mem,
                                std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
                            )
                            .as_bool()
                            {
                                (mem.WorkingSetSize as f64 / (1024.0 * 1024.0)) as f32
                            } else {
                                0.0
                            };
                            let _ = CloseHandle(proc_h);
                            let gpu_pct = if gpu_readable {
                                Some(per_pid_gpu.get(&pid).copied().unwrap_or(0.0))
                            } else {
                                None
                            };
                            if cpu_pct > 0.05
                                || mem_mb >= 20.0
                                || gpu_pct.is_some_and(|g| g >= 0.5)
                            {
                                out.push(ProcessPerfItem {
                                    pid,
                                    name,
                                    cpu_pct,
                                    mem_mb,
                                    gpu_pct,
                                    instance_count: 1,
                                });
                            }
                        }
                    }
                    if Process32NextW(snap, &mut pe).is_err() {
                        break;
                    }
                }
            }
            let _ = CloseHandle(snap);
        }
        prev_map.retain(|pid, _| seen.contains(pid));
        group_processes_for_panel(out, limit)
    }

    struct PhysicalGpuInfo {
        luid_tokens: HashSet<String>,
        primary_luid: Option<String>,
        primary_name: Option<String>,
        primary_vram_total_mb: Option<f32>,
    }

    fn discover_physical_gpus() -> PhysicalGpuInfo {
        let mut luid_tokens = HashSet::new();
        let mut primary_luid: Option<String> = None;
        let mut primary_name: Option<String> = None;
        let mut primary_vram_bytes: usize = 0;
        let Ok(factory) = (unsafe { CreateDXGIFactory1::<IDXGIFactory1>() }) else {
            return PhysicalGpuInfo {
                luid_tokens,
                primary_luid,
                primary_name,
                primary_vram_total_mb: None,
            };
        };
        let mut idx = 0u32;
        while let Ok(adapter) = unsafe { factory.EnumAdapters1(idx) } {
            idx += 1;
            let adapter: IDXGIAdapter1 = adapter;
            let Ok(desc) = (unsafe { adapter.GetDesc1() }) else {
                continue;
            };
            let end = desc
                .Description
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(desc.Description.len());
            let name = String::from_utf16_lossy(&desc.Description[..end])
                .trim()
                .to_owned();
            let is_sw = (desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32) != 0;
            if is_virtual_display_adapter(&name, is_sw) {
                continue;
            }
            let tok = format!(
                "luid_0x{:08x}_0x{:08x}",
                desc.AdapterLuid.HighPart as u32, desc.AdapterLuid.LowPart
            );
            luid_tokens.insert(tok.clone());
            // 优先选专用显存最大的独立 GPU 作为主名称与显存总量基准
            if primary_name.is_none() || desc.DedicatedVideoMemory > primary_vram_bytes {
                primary_vram_bytes = desc.DedicatedVideoMemory;
                primary_luid = Some(tok);
                primary_name = Some(name);
            }
        }
        let primary_vram_total_mb = (primary_vram_bytes > 0)
            .then_some((primary_vram_bytes as f64 / (1024.0 * 1024.0)) as f32);
        PhysicalGpuInfo {
            luid_tokens,
            primary_luid,
            primary_name,
            primary_vram_total_mb,
        }
    }

    struct PdhDiskActivityQuery {
        query: isize,
        idle_counter: Option<isize>,
        read_counter: Option<isize>,
        write_counter: Option<isize>,
        primed: bool,
    }

    impl PdhDiskActivityQuery {
        fn open() -> Option<Self> {
            let mut query = 0isize;
            unsafe {
                if PdhOpenQueryW(PCWSTR::null(), 0, &mut query) != 0 {
                    return None;
                }
                let add = |path: &str| -> Option<isize> {
                    let wide: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
                    let mut counter = 0isize;
                    if PdhAddEnglishCounterW(query, PCWSTR(wide.as_ptr()), 0, &mut counter) == 0 {
                        Some(counter)
                    } else {
                        None
                    }
                };
                let idle_counter = add(r"\PhysicalDisk(_Total)\% Idle Time");
                let read_counter = add(r"\PhysicalDisk(_Total)\Disk Read Bytes/sec");
                let write_counter = add(r"\PhysicalDisk(_Total)\Disk Write Bytes/sec");
                if idle_counter.is_none() && read_counter.is_none() && write_counter.is_none() {
                    let _ = PdhCloseQuery(query);
                    return None;
                }
                let _ = PdhCollectQueryData(query);
                Some(Self {
                    query,
                    idle_counter,
                    read_counter,
                    write_counter,
                    primed: false,
                })
            }
        }

        fn read_double(counter: Option<isize>) -> Option<f64> {
            let h = counter?;
            let mut val = PDH_FMT_COUNTERVALUE::default();
            let st = unsafe { PdhGetFormattedCounterValue(h, PDH_FMT_DOUBLE, None, &mut val) };
            if st != 0 || val.CStatus != 0 {
                return None;
            }
            let d = unsafe { val.Anonymous.doubleValue };
            if d.is_finite() && d >= 0.0 {
                Some(d)
            } else {
                None
            }
        }

        fn sample(&mut self) -> (Option<f64>, Option<f64>, Option<f32>) {
            let ok = unsafe { PdhCollectQueryData(self.query) == 0 };
            if !ok {
                return (None, None, None);
            }
            if !self.primed {
                self.primed = true;
                return (None, None, None);
            }
            let read_bps = Self::read_double(self.read_counter);
            let write_bps = Self::read_double(self.write_counter);
            let busy_pct = Self::read_double(self.idle_counter)
                .map(|idle| (100.0 - idle).clamp(0.0, 100.0) as f32);
            (read_bps, write_bps, busy_pct)
        }
    }

    impl Drop for PdhDiskActivityQuery {
        fn drop(&mut self) {
            unsafe {
                let _ = PdhCloseQuery(self.query);
            }
        }
    }

    struct PdhWildcardQuery {
        query: isize,
        counter: isize,
        primed: bool,
    }

    impl PdhWildcardQuery {
        fn open(path: &str) -> Option<Self> {
            let mut query = 0isize;
            let mut counter = 0isize;
            let wide: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
            unsafe {
                if PdhOpenQueryW(PCWSTR::null(), 0, &mut query) != 0 {
                    return None;
                }
                if PdhAddEnglishCounterW(query, PCWSTR(wide.as_ptr()), 0, &mut counter) != 0 {
                    let _ = PdhCloseQuery(query);
                    return None;
                }
                let _ = PdhCollectQueryData(query);
            }
            Some(Self {
                query,
                counter,
                primed: true,
            })
        }

        fn collect_values(&mut self) -> Vec<(String, f64)> {
            let mut out = Vec::new();
            unsafe {
                if PdhCollectQueryData(self.query) != 0 {
                    return out;
                }
                if !self.primed {
                    self.primed = true;
                    return out;
                }
                let mut buf_size = 0u32;
                let mut item_count = 0u32;
                let st = PdhGetFormattedCounterArrayW(
                    self.counter,
                    PDH_FMT_DOUBLE,
                    &mut buf_size,
                    &mut item_count,
                    None,
                );
                if st != PDH_MORE_DATA || buf_size == 0 || item_count == 0 {
                    return out;
                }
                let elem_sz = std::mem::size_of::<PDH_FMT_COUNTERVALUE_ITEM_W>();
                let alloc_elems = (buf_size as usize).div_ceil(elem_sz).max(item_count as usize);
                let mut buf = vec![PDH_FMT_COUNTERVALUE_ITEM_W::default(); alloc_elems];
                let st2 = PdhGetFormattedCounterArrayW(
                    self.counter,
                    PDH_FMT_DOUBLE,
                    &mut buf_size,
                    &mut item_count,
                    Some(buf.as_mut_ptr()),
                );
                if st2 != 0 {
                    return out;
                }
                for item in buf.iter().take(item_count as usize) {
                    if item.FmtValue.CStatus != 0 || item.szName.0.is_null() {
                        continue;
                    }
                    let mut len = 0usize;
                    while *item.szName.0.add(len) != 0 && len < 260 {
                        len += 1;
                    }
                    let name =
                        String::from_utf16_lossy(std::slice::from_raw_parts(item.szName.0, len));
                    let val = item.FmtValue.Anonymous.doubleValue;
                    out.push((name, val));
                }
            }
            out
        }
    }

    impl Drop for PdhWildcardQuery {
        fn drop(&mut self) {
            unsafe {
                let _ = PdhCloseQuery(self.query);
            }
        }
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct NvmlMemory {
        total: u64,
        free: u64,
        used: u64,
    }

    type NvmlReturn = c_int;
    type NvmlDevice = *mut c_void;
    type FnNvmlInit = unsafe extern "C" fn() -> NvmlReturn;
    type FnNvmlShutdown = unsafe extern "C" fn() -> NvmlReturn;
    type FnNvmlGetHandle = unsafe extern "C" fn(c_uint, *mut NvmlDevice) -> NvmlReturn;
    type FnNvmlGetPower = unsafe extern "C" fn(NvmlDevice, *mut c_uint) -> NvmlReturn;
    type FnNvmlGetTemp = unsafe extern "C" fn(NvmlDevice, c_uint, *mut c_uint) -> NvmlReturn;
    type FnNvmlGetMem = unsafe extern "C" fn(NvmlDevice, *mut NvmlMemory) -> NvmlReturn;

    struct NvmlDynamic {
        lib: HMODULE,
        shutdown: Option<FnNvmlShutdown>,
        device: NvmlDevice,
        get_power: Option<FnNvmlGetPower>,
        get_temp: Option<FnNvmlGetTemp>,
        get_mem: Option<FnNvmlGetMem>,
    }

    // `NvmlDynamic` 仅在单后台工作线程 `pawkit-perf-monitor` 内拥有与访问
    unsafe impl Send for NvmlDynamic {}

    impl NvmlDynamic {
        fn try_load() -> Option<Self> {
            unsafe {
                let dll: Vec<u16> = "nvml.dll\0".encode_utf16().collect();
                let lib = LoadLibraryW(PCWSTR(dll.as_ptr())).ok()?;
                let load_sym = |name: &[u8]| -> Option<*const ()> {
                    GetProcAddress(lib, PCSTR(name.as_ptr()))
                        .map(|f| f as *const ())
                };
                let init_ptr = load_sym(b"nvmlInit_v2\0").or_else(|| load_sym(b"nvmlInit\0"));
                let handle_ptr = load_sym(b"nvmlDeviceGetHandleByIndex_v2\0")
                    .or_else(|| load_sym(b"nvmlDeviceGetHandleByIndex\0"));
                let shutdown_ptr = load_sym(b"nvmlShutdown\0");
                let power_ptr = load_sym(b"nvmlDeviceGetPowerUsage\0");
                let temp_ptr = load_sym(b"nvmlDeviceGetTemperature\0");
                let mem_ptr = load_sym(b"nvmlDeviceGetMemoryInfo\0");
                let (Some(init_p), Some(handle_p)) = (init_ptr, handle_ptr) else {
                    let _ = FreeLibrary(lib);
                    return None;
                };
                let init: FnNvmlInit = std::mem::transmute(init_p);
                let get_handle: FnNvmlGetHandle = std::mem::transmute(handle_p);
                if init() != 0 {
                    let _ = FreeLibrary(lib);
                    return None;
                }
                let mut device: NvmlDevice = std::ptr::null_mut();
                if get_handle(0, &mut device) != 0 || device.is_null() {
                    if let Some(sp) = shutdown_ptr {
                        let sh: FnNvmlShutdown = std::mem::transmute(sp);
                        let _ = sh();
                    }
                    let _ = FreeLibrary(lib);
                    return None;
                }
                Some(Self {
                    lib,
                    shutdown: shutdown_ptr.map(|p| std::mem::transmute(p)),
                    device,
                    get_power: power_ptr.map(|p| std::mem::transmute(p)),
                    get_temp: temp_ptr.map(|p| std::mem::transmute(p)),
                    get_mem: mem_ptr.map(|p| std::mem::transmute(p)),
                })
            }
        }

        fn read_telemetry(&self) -> (Option<f32>, Option<f32>, Option<(f32, f32)>) {
            let temp = self.get_temp.and_then(|f| unsafe {
                let mut c = 0u32;
                if f(self.device, 0, &mut c) == 0 && (10..=125).contains(&c) {
                    Some(c as f32)
                } else {
                    None
                }
            });
            let power = self.get_power.and_then(|f| unsafe {
                let mut mw = 0u32;
                if f(self.device, &mut mw) == 0 && mw > 0 && mw <= 1_500_000 {
                    Some(mw as f32 / 1000.0)
                } else {
                    None
                }
            });
            let vram = self.get_mem.and_then(|f| unsafe {
                let mut m = NvmlMemory::default();
                if f(self.device, &mut m) == 0 && m.total > 0 {
                    let mib = 1024.0 * 1024.0;
                    Some(((m.used as f64 / mib) as f32, (m.total as f64 / mib) as f32))
                } else {
                    None
                }
            });
            (temp, power, vram)
        }
    }

    impl Drop for NvmlDynamic {
        fn drop(&mut self) {
            unsafe {
                if let Some(sh) = self.shutdown {
                    let _ = sh();
                }
                let _ = FreeLibrary(self.lib);
            }
        }
    }

    pub(super) struct GpuFullSample {
        pub pct: Option<f32>,
        pub name: Option<String>,
        pub vram_used_mb: Option<f32>,
        pub vram_total_mb: Option<f32>,
        pub engines: Vec<GpuEngineItem>,
        pub per_pid_gpu: HashMap<u32, f32>,
    }

    #[derive(Default)]
    pub(super) struct WinSamplerState {
        gpu_info: Option<PhysicalGpuInfo>,
        gpu_pdh: Option<PdhWildcardQuery>,
        gpu_pdh_attempted: bool,
        gpu_vram_pdh: Option<PdhWildcardQuery>,
        gpu_vram_attempted: bool,
        disk_pdh: Option<PdhDiskActivityQuery>,
        disk_pdh_attempted: bool,
        acpi_temp_pdh: Option<PdhWildcardQuery>,
        acpi_temp_attempted: bool,
        nvml: Option<NvmlDynamic>,
        nvml_attempted: bool,
    }

    impl WinSamplerState {
        pub(super) fn reset(&mut self) {
            self.gpu_pdh = None;
            self.gpu_pdh_attempted = false;
            self.gpu_vram_pdh = None;
            self.gpu_vram_attempted = false;
            self.disk_pdh = None;
            self.disk_pdh_attempted = false;
            self.acpi_temp_pdh = None;
            self.acpi_temp_attempted = false;
        }

        pub(super) fn rest_panel_extras(&mut self) {
            self.gpu_vram_pdh = None;
            self.gpu_vram_attempted = false;
            self.disk_pdh = None;
            self.disk_pdh_attempted = false;
        }

        pub(super) fn sample_gpu_full(&mut self, include_extras: bool) -> GpuFullSample {
            if self.gpu_info.is_none() {
                self.gpu_info = Some(discover_physical_gpus());
            }
            let info = self.gpu_info.as_ref().unwrap();
            if !self.gpu_pdh_attempted {
                self.gpu_pdh_attempted = true;
                self.gpu_pdh =
                    PdhWildcardQuery::open(r"\GPU Engine(*)\Utilization Percentage");
            }
            let (pct, engines, per_pid_gpu) = self
                .gpu_pdh
                .as_mut()
                .map(|q| {
                    let vals = q.collect_values();
                    let refs: Vec<(&str, f64)> =
                        vals.iter().map(|(s, v)| (s.as_str(), *v)).collect();
                    aggregate_gpu_engine_details(&refs, &info.luid_tokens)
                })
                .unwrap_or_else(|| (None, Vec::new(), HashMap::new()));

            let vram_used_mb = if include_extras {
                if !self.gpu_vram_attempted {
                    self.gpu_vram_attempted = true;
                    self.gpu_vram_pdh =
                        PdhWildcardQuery::open(r"\GPU Adapter Memory(*)\Dedicated Usage");
                }
                self.gpu_vram_pdh.as_mut().and_then(|q| {
                    let vals = q.collect_values();
                    let refs: Vec<(&str, f64)> =
                        vals.iter().map(|(s, v)| (s.as_str(), *v)).collect();
                    aggregate_gpu_vram_used_mb(
                        &refs,
                        info.primary_luid.as_deref(),
                        &info.luid_tokens,
                    )
                })
            } else {
                None
            };

            GpuFullSample {
                pct,
                name: info.primary_name.clone(),
                vram_used_mb,
                vram_total_mb: info.primary_vram_total_mb,
                engines,
                per_pid_gpu,
            }
        }

        pub(super) fn sample_disk_activity(&mut self) -> (Option<f64>, Option<f64>, Option<f32>) {
            if !self.disk_pdh_attempted {
                self.disk_pdh_attempted = true;
                self.disk_pdh = PdhDiskActivityQuery::open();
            }
            self.disk_pdh
                .as_mut()
                .map_or((None, None, None), PdhDiskActivityQuery::sample)
        }

        pub(super) fn is_hybrid_gpu(&mut self) -> bool {
            if self.gpu_info.is_none() {
                self.gpu_info = Some(discover_physical_gpus());
            }
            self.gpu_info
                .as_ref()
                .is_some_and(|info| info.luid_tokens.len() >= 2)
        }

        pub(super) fn sample_nvml(&mut self) -> (Option<f32>, Option<f32>, Option<(f32, f32)>) {
            let guard = ProbeGuard::global();
            if guard.is_stopped("sensor", "nvml", "nvml") {
                return (None, None, None);
            }
            if !self.nvml_attempted {
                self.nvml_attempted = true;
                self.nvml = guard
                    .run_guarded("sensor", "nvml", "nvml", "NVIDIA 显卡温度与功耗", || {
                        NvmlDynamic::try_load()
                    })
                    .flatten();
            }
            let Some(nvml) = self.nvml.as_ref() else {
                return (None, None, None);
            };
            let res = guard
                .run_guarded("sensor", "nvml", "nvml", "NVIDIA 显卡温度与功耗", || {
                    nvml.read_telemetry()
                })
                .unwrap_or((None, None, None));
            if res.0.is_some() || res.1.is_some() || res.2.is_some() {
                guard.mark_verified("sensor", "nvml", "nvml");
            }
            res
        }

        pub(super) fn sample_acpi_temp(&mut self) -> Option<f32> {
            let guard = ProbeGuard::global();
            if guard.is_stopped("sensor", "acpi", "thermal_zone") {
                return None;
            }
            if !self.acpi_temp_attempted {
                self.acpi_temp_attempted = true;
                self.acpi_temp_pdh = guard
                    .run_guarded(
                        "sensor",
                        "acpi",
                        "thermal_zone",
                        "主板 ACPI 温度计数器",
                        || PdhWildcardQuery::open(r"\Thermal Zone Information(*)\Temperature"),
                    )
                    .flatten();
            }
            let q = self.acpi_temp_pdh.as_mut()?;
            let vals = guard.run_guarded(
                "sensor",
                "acpi",
                "thermal_zone",
                "主板 ACPI 温度计数器",
                || q.collect_values(),
            )?;
            let mut max_c: Option<f32> = None;
            for (_, kelvin) in vals {
                if !kelvin.is_finite() {
                    continue;
                }
                // 部分 ACPI 计数器返回 0.1K，部分返回 K
                let c = if kelvin > 1000.0 {
                    (kelvin / 10.0) - 273.15
                } else {
                    kelvin - 273.15
                };
                if (10.0..=125.0).contains(&c) {
                    let cf = c as f32;
                    max_c = Some(max_c.map_or(cf, |m| m.max(cf)));
                }
            }
            if max_c.is_some() {
                guard.mark_verified("sensor", "acpi", "thermal_zone");
            }
            max_c
        }
    }

    // 显式保留 c_char 引用防止跨版本 lint 漂移
    const _: usize = std::mem::size_of::<c_char>();
}
