//! Pawkit 内置轻量系统性能监测插件（`perf-monitor`）：
//! - **严格按需采样**：插件停用且无常驻指标时工作线程完全阻塞休眠（0 唤醒、0 CPU 轮询）；
//!   收起态仅勾选 1~2 项胶囊常驻指标时只采样对应轻量项；仅在展开性能页时采样磁盘与 Top 进程；
//! - **数据诚实原则**：硬件温度/功耗等计数器若因硬件或权限不可读，严格返回 `None`（UI 显示 `--`），绝不编造估算值。

mod bridges;
mod samplers;
mod traffic;

pub use bridges::{CpuBridgeSample, SensorSource};
pub use samplers::{
    aggregate_gpu_engine_details, aggregate_gpu_engine_samples, compute_cpu_busy_pct,
    compute_rate_bps, group_processes_for_panel, rank_top_processes,
    is_virtual_display_adapter,
};
pub use traffic::TrafficTotals;

/// 展开态性能趋势图保留的历史采样点数（1.5s 间隔下约覆盖最近 60 秒）。
pub const PERF_HISTORY_LEN: usize = 40;

use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;

/// 折叠态胶囊最多允许常驻的系统性能指标数量。
pub const MAX_CAPSULE_PERF_METRICS: usize = 2;

const SAMPLE_INTERVAL: Duration = Duration::from_millis(1500);
const PRIME_FOLLOWUP_INTERVAL: Duration = Duration::from_millis(260);

pub fn plugin_meta() -> pawkit_core::PluginMeta {
    pawkit_core::PluginMeta {
        id: "perf-monitor".into(),
        name: "系统性能".into(),
        version: env!("CARGO_PKG_VERSION").into(),
        description: "按需采样的轻量系统性能监测（CPU / 内存 / GPU / 温度 / 功耗 / 网速 / Top 进程）"
            .into(),
        author: "Pawkit".into(),
        category: pawkit_core::PluginCategory::SystemGuard,
        origin: pawkit_core::PluginOrigin::Builtin,
        default_enabled: true,
        has_panel: true,
        has_capsule: true,
        has_settings: true,
        keywords: vec![
            "perf".into(),
            "performance".into(),
            "cpu".into(),
            "ram".into(),
            "gpu".into(),
            "temp".into(),
            "power".into(),
            "net".into(),
            "性能".into(),
            "监控".into(),
            "内存".into(),
            "显卡".into(),
            "温度".into(),
            "功耗".into(),
            "网速".into(),
        ],
    }
}

/// 支持常驻顶部灵动胶囊的系统性能指标枚举。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PerfMetricKind {
    Cpu,
    Ram,
    Gpu,
    Temp,
    Power,
    Net,
}

impl PerfMetricKind {
    pub const ALL: [Self; 6] = [
        Self::Cpu,
        Self::Ram,
        Self::Gpu,
        Self::Temp,
        Self::Power,
        Self::Net,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Cpu => "CPU 占用",
            Self::Ram => "内存占用",
            Self::Gpu => "GPU 占用",
            Self::Temp => "温度",
            Self::Power => "功耗",
            Self::Net => "实时网速",
        }
    }

    pub const fn short_label(self) -> &'static str {
        match self {
            Self::Cpu => "CPU",
            Self::Ram => "RAM",
            Self::Gpu => "GPU",
            Self::Temp => "TMP",
            Self::Power => "PWR",
            Self::Net => "NET",
        }
    }
}

/// 归一化胶囊常驻性能指标列表（去重并截断至最多 2 项）。
pub fn sanitize_capsule_perf_metrics(metrics: &mut Vec<PerfMetricKind>) {
    let mut out = Vec::with_capacity(MAX_CAPSULE_PERF_METRICS);
    for &m in metrics.iter() {
        if !out.contains(&m) {
            out.push(m);
            if out.len() >= MAX_CAPSULE_PERF_METRICS {
                break;
            }
        }
    }
    *metrics = out;
}

/// 采样需求声明：驱动后台线程按需精确启停与指标裁剪。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PerfSampleDemand {
    pub enabled: bool,
    pub panel_open: bool,
    pub capsule_metrics: Vec<PerfMetricKind>,
    /// 累计流量统计周期：`0` = 当天（本地 0 点起），`7` = 近 7 天，`30` = 近 30 天。
    pub traffic_period_days: u8,
}

impl PerfSampleDemand {
    /// 当插件未启用，或面板收起且未固定任何胶囊指标时，判定为完全闲置（0 轮询）。
    pub fn is_idle(&self) -> bool {
        !self.enabled || (!self.panel_open && self.capsule_metrics.is_empty())
    }

    pub fn wants(&self, kind: PerfMetricKind) -> bool {
        if !self.enabled {
            return false;
        }
        self.panel_open || self.capsule_metrics.contains(&kind)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ProcessPerfItem {
    pub pid: u32,
    pub name: String,
    pub cpu_pct: f32,
    pub mem_mb: f32,
    /// 进程在物理显卡各引擎上的峰值占用（来自 Windows GPU Engine 计数器，不可读时为 `None`）。
    pub gpu_pct: Option<f32>,
    /// 同名可执行文件合并后的进程实例数（单进程为 `1`）。
    pub instance_count: u16,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct GpuEngineItem {
    pub name: String,
    pub pct: f32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct DiskDriveItem {
    /// 盘符标识（如 `"C"`、`"D"`）。
    pub letter: String,
    pub used_pct: f32,
    pub free_gb: f32,
    pub total_gb: f32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PerfSnapshot {
    pub cpu_pct: Option<f32>,
    pub cpu_cores: u32,
    /// 各逻辑核心实时忙碌百分比（仅性能面板展开时按需采样，供柱状 / 高核点阵热力图绘制）。
    pub per_core_pct: Vec<f32>,
    /// 最近约 60 秒 CPU 总占用趋势（`0.0..=100.0`）。
    pub cpu_history: Vec<f32>,
    pub ram_pct: Option<f32>,
    pub ram_used_gb: Option<f32>,
    pub ram_total_gb: Option<f32>,
    /// Windows 系统文件缓存（GB，来自 `GetPerformanceInfo::SystemCache`）。
    pub ram_cached_gb: Option<f32>,
    /// 已提交虚拟内存与提交上限（GB）。
    pub ram_commit_used_gb: Option<f32>,
    pub ram_commit_limit_gb: Option<f32>,
    pub gpu_pct: Option<f32>,
    pub gpu_name: Option<String>,
    /// 最近约 60 秒 GPU 总占用趋势（`0.0..=100.0`）。
    pub gpu_history: Vec<f32>,
    /// 主物理显卡专用显存已用与总量（MiB，不可读时严格为 `None`）。
    pub gpu_vram_used_mb: Option<f32>,
    pub gpu_vram_total_mb: Option<f32>,
    /// 物理显卡各活跃引擎分项占用（如 `3D` / `Copy` / `Decode` / `Encode`）。
    pub gpu_engines: Vec<GpuEngineItem>,
    pub cpu_temp_c: Option<f32>,
    /// CPU 温度/功耗来源标签（如 `"HWiNFO"`、`"LibreHardwareMonitor"`、`"ACPI"`）。
    pub cpu_temp_source: Option<String>,
    pub gpu_temp_c: Option<f32>,
    pub cpu_power_w: Option<f32>,
    pub gpu_power_w: Option<f32>,
    /// 最近约 60 秒实测总功耗趋势（W）。
    pub power_history: Vec<f32>,
    pub net_up_bps: Option<f64>,
    pub net_down_bps: Option<f64>,
    /// 最近约 60 秒下载 / 上传速率趋势（字节/秒）。
    pub net_down_history: Vec<f64>,
    pub net_up_history: Vec<f64>,
    pub net_period_days: u8,
    pub net_period_down_bytes: Option<u64>,
    pub net_period_up_bytes: Option<u64>,
    pub disk_used_pct: Option<f32>,
    pub disk_free_gb: Option<f32>,
    pub disk_total_gb: Option<f32>,
    /// 全部本地固定磁盘分区列表（系统盘排首位）。
    pub disks: Vec<DiskDriveItem>,
    /// 物理磁盘实时读写速率（字节/秒）与活动时间占比（`0.0..=100.0`）。
    pub disk_read_bps: Option<f64>,
    pub disk_write_bps: Option<f64>,
    pub disk_busy_pct: Option<f32>,
    pub top_processes: Vec<ProcessPerfItem>,
    pub updated_unix: i64,
}

impl PerfSnapshot {
    /// 可读最高硬件温度（优先 GPU 或 CPU 实测温度；无硬件传感器时严格返回 `None`）。
    pub fn best_temp_c(&self) -> Option<f32> {
        match (self.cpu_temp_c, self.gpu_temp_c) {
            (Some(c), Some(g)) => Some(c.max(g)),
            (Some(c), None) => Some(c),
            (None, Some(g)) => Some(g),
            (None, None) => None,
        }
    }

    /// 可读总实测功耗（W；无可用硬件功耗传感器时严格返回 `None`）。
    pub fn best_power_w(&self) -> Option<f32> {
        match (self.cpu_power_w, self.gpu_power_w) {
            (Some(c), Some(g)) => Some(c + g),
            (Some(c), None) => Some(c),
            (None, Some(g)) => Some(g),
            (None, None) => None,
        }
    }

    /// 专用显存占用比例（`0.0..=1.0`）。
    pub fn gpu_vram_frac(&self) -> Option<f32> {
        match (self.gpu_vram_used_mb, self.gpu_vram_total_mb) {
            (Some(u), Some(t)) if t > 1.0 => Some((u / t).clamp(0.0, 1.0)),
            _ => None,
        }
    }

    /// 系统文件缓存占物理总内存比例（`0.0..=1.0`）。
    pub fn ram_cached_frac(&self) -> Option<f32> {
        match (self.ram_cached_gb, self.ram_total_gb) {
            (Some(c), Some(t)) if t > 0.1 => Some((c / t).clamp(0.0, 1.0)),
            _ => None,
        }
    }

    /// 已提交内存占提交上限比例（`0.0..=1.0`）。
    pub fn ram_commit_frac(&self) -> Option<f32> {
        match (self.ram_commit_used_gb, self.ram_commit_limit_gb) {
            (Some(u), Some(l)) if l > 0.1 => Some((u / l).clamp(0.0, 1.0)),
            _ => None,
        }
    }

    /// 趋势窗口内的实测平均功耗（W）。
    pub fn power_avg_w(&self) -> Option<f32> {
        if self.power_history.is_empty() {
            return None;
        }
        let sum: f32 = self.power_history.iter().copied().sum();
        Some(sum / self.power_history.len() as f32)
    }

    /// 进程列表中是否包含可读的 GPU 占用读数。
    pub fn has_process_gpu(&self) -> bool {
        self.top_processes.iter().any(|p| p.gpu_pct.is_some())
    }

    /// 格式化单条胶囊常驻性能指标（普通指标为单行 `标签 + 数值`，网速为双行堆叠 `↑上传` 在上、`↓下载` 在下）。
    pub fn format_capsule_pill(&self, kind: PerfMetricKind) -> CapsulePerfText {
        match kind {
            PerfMetricKind::Cpu => CapsulePerfText::Single {
                label: kind.short_label(),
                value: format_pct_or_dash(self.cpu_pct),
                level_01: self.cpu_pct.map(|v| (v / 100.0).clamp(0.0, 1.0)),
            },
            PerfMetricKind::Ram => CapsulePerfText::Single {
                label: kind.short_label(),
                value: format_pct_or_dash(self.ram_pct),
                level_01: self.ram_pct.map(|v| (v / 100.0).clamp(0.0, 1.0)),
            },
            PerfMetricKind::Gpu => CapsulePerfText::Single {
                label: kind.short_label(),
                value: format_pct_or_dash(self.gpu_pct),
                level_01: self.gpu_pct.map(|v| (v / 100.0).clamp(0.0, 1.0)),
            },
            PerfMetricKind::Temp => {
                let t = self.best_temp_c();
                CapsulePerfText::Single {
                    label: kind.short_label(),
                    value: t.map_or_else(|| "--".into(), |v| format!("{v:.0}°")),
                    level_01: t.map(|v| ((v - 30.0) / 65.0).clamp(0.0, 1.0)),
                }
            }
            PerfMetricKind::Power => {
                let p = self.best_power_w();
                CapsulePerfText::Single {
                    label: kind.short_label(),
                    value: p.map_or_else(|| "--".into(), |v| format!("{v:.0}W")),
                    level_01: p.map(|v| (v / 250.0).clamp(0.0, 1.0)),
                }
            }
            PerfMetricKind::Net => CapsulePerfText::NetStacked {
                up: format!("↑{}", format_rate_compact(self.net_up_bps)),
                down: format!("↓{}", format_rate_compact(self.net_down_bps)),
            },
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum CapsulePerfText {
    Single {
        label: &'static str,
        value: String,
        level_01: Option<f32>,
    },
    /// 网速紧凑双行排版：上传在上、下载在下。
    NetStacked { up: String, down: String },
}

pub fn format_pct_or_dash(pct: Option<f32>) -> String {
    pct.map_or_else(|| "--".into(), |v| format!("{:.0}%", v.clamp(0.0, 100.0)))
}

/// 紧凑格式化网络速率（`--` / `0K` / `48K` / `1.2M` / `18M` / `1.4G`）。
pub fn format_rate_compact(bps: Option<f64>) -> String {
    let Some(bps) = bps.filter(|v| v.is_finite() && *v >= 0.0) else {
        return "--".into();
    };
    let kb = bps / 1024.0;
    if kb < 1000.0 {
        format!("{kb:.0}K")
    } else {
        let mb = kb / 1024.0;
        if mb < 10.0 {
            format!("{mb:.1}M")
        } else if mb < 1000.0 {
            format!("{mb:.0}M")
        } else {
            let gb = mb / 1024.0;
            format!("{gb:.1}G")
        }
    }
}

/// 格式化累计流量字节数（`--` / `512 KB` / `48.2 MB` / `2.31 GB` / `1.12 TB`）。
pub fn format_bytes_compact(bytes: Option<u64>) -> String {
    let Some(bytes) = bytes else {
        return "--".into();
    };
    const KIB: f64 = 1024.0;
    const MIB: f64 = KIB * 1024.0;
    const GIB: f64 = MIB * 1024.0;
    const TIB: f64 = GIB * 1024.0;
    let b = bytes as f64;
    if b < MIB {
        format!("{:.0} KB", (b / KIB).max(0.0))
    } else if b < GIB {
        format!("{:.1} MB", b / MIB)
    } else if b < TIB {
        format!("{:.2} GB", b / GIB)
    } else {
        format!("{:.2} TB", b / TIB)
    }
}

enum ControlMsg {
    UpdateDemand(PerfSampleDemand),
    Stop,
}

/// 按需采样系统性能后台服务。
pub struct PerfMonitorService {
    snapshot: Arc<Mutex<PerfSnapshot>>,
    demand: Arc<Mutex<PerfSampleDemand>>,
    ctrl: mpsc::Sender<ControlMsg>,
    sample_count: Arc<AtomicUsize>,
}

impl PerfMonitorService {
    pub fn start(on_update: impl Fn() + Send + Sync + 'static) -> Self {
        let snapshot = Arc::new(Mutex::new(PerfSnapshot::default()));
        let demand = Arc::new(Mutex::new(PerfSampleDemand::default()));
        let sample_count = Arc::new(AtomicUsize::new(0));
        let (ctrl_tx, ctrl_rx) = mpsc::channel::<ControlMsg>();

        let snap_bg = Arc::clone(&snapshot);
        let demand_bg = Arc::clone(&demand);
        let count_bg = Arc::clone(&sample_count);
        let on_update: Arc<dyn Fn() + Send + Sync> = Arc::new(on_update);

        let _ = std::thread::Builder::new()
            .name("pawkit-perf-monitor".into())
            .spawn(move || {
                let mut current_demand = PerfSampleDemand::default();
                let mut sampler = samplers::NativeSampler::default();
                loop {
                    if current_demand.is_idle() {
                        sampler.reset_baselines();
                        match ctrl_rx.recv() {
                            Ok(ControlMsg::UpdateDemand(next)) => {
                                current_demand = next;
                                continue;
                            }
                            Ok(ControlMsg::Stop) | Err(_) => return,
                        }
                    }

                    // 排干最新需求变更
                    let mut should_stop = false;
                    while let Ok(msg) = ctrl_rx.try_recv() {
                        match msg {
                            ControlMsg::UpdateDemand(next) => current_demand = next,
                            ControlMsg::Stop => {
                                should_stop = true;
                                break;
                            }
                        }
                    }
                    if should_stop {
                        return;
                    }
                    if current_demand.is_idle() {
                        continue;
                    }

                    let prev = snap_bg
                        .lock()
                        .map(|g| g.clone())
                        .unwrap_or_default();
                    let next_snap = sampler.sample(&current_demand, &prev, &on_update);
                    let needs_fast_delta = (current_demand.wants(PerfMetricKind::Cpu)
                        && next_snap.cpu_pct.is_none())
                        || (current_demand.wants(PerfMetricKind::Net)
                            && next_snap.net_down_bps.is_none());
                    count_bg.fetch_add(1, Ordering::Relaxed);
                    if let Ok(mut g) = snap_bg.lock() {
                        *g = next_snap;
                    }
                    if let Ok(mut d) = demand_bg.lock() {
                        *d = current_demand.clone();
                    }
                    on_update();

                    let wait = if needs_fast_delta {
                        PRIME_FOLLOWUP_INTERVAL
                    } else {
                        SAMPLE_INTERVAL
                    };
                    match ctrl_rx.recv_timeout(wait) {
                        Ok(ControlMsg::UpdateDemand(next)) => current_demand = next,
                        Ok(ControlMsg::Stop) | Err(mpsc::RecvTimeoutError::Disconnected) => {
                            return;
                        }
                        Err(mpsc::RecvTimeoutError::Timeout) => {}
                    }
                }
            });

        Self {
            snapshot,
            demand,
            ctrl: ctrl_tx,
            sample_count,
        }
    }

    pub fn sync_demand(&self, mut next: PerfSampleDemand) {
        sanitize_capsule_perf_metrics(&mut next.capsule_metrics);
        let changed = self
            .demand
            .lock()
            .map(|mut d| {
                if *d != next {
                    *d = next.clone();
                    true
                } else {
                    false
                }
            })
            .unwrap_or(true);
        if changed {
            let _ = self.ctrl.send(ControlMsg::UpdateDemand(next));
        }
    }

    pub fn snapshot(&self) -> PerfSnapshot {
        self.snapshot
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    pub fn sample_count(&self) -> usize {
        self.sample_count.load(Ordering::Relaxed)
    }
}

impl Drop for PerfMonitorService {
    fn drop(&mut self) {
        let _ = self.ctrl.send(ControlMsg::Stop);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn plugin_meta_matches_perf_monitor_spec() {
        let meta = plugin_meta();
        assert_eq!(meta.id, "perf-monitor");
        assert_eq!(meta.name, "系统性能");
        assert!(meta.default_enabled);
        assert!(meta.has_panel && meta.has_capsule && meta.has_settings);
        assert_eq!(meta.category, pawkit_core::PluginCategory::SystemGuard);
        assert_eq!(meta.origin, pawkit_core::PluginOrigin::Builtin);
    }

    #[test]
    fn idle_demand_performs_zero_background_sampling() {
        let svc = PerfMonitorService::start(|| {});
        svc.sync_demand(PerfSampleDemand {
            enabled: true,
            panel_open: false,
            capsule_metrics: vec![],
            traffic_period_days: 0,
        });
        std::thread::sleep(Duration::from_millis(60));
        assert_eq!(
            svc.sample_count(),
            0,
            "面板未展开且无常驻胶囊指标时不得执行任何后台采样"
        );

        // 启用一个常驻指标后立即按需采样
        svc.sync_demand(PerfSampleDemand {
            enabled: true,
            panel_open: false,
            capsule_metrics: vec![PerfMetricKind::Ram],
            traffic_period_days: 0,
        });
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        while svc.sample_count() == 0 && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(15));
        }
        assert!(svc.sample_count() >= 1, "激活需求后应立即产出首帧快照");
    }

    #[test]
    fn panel_open_demand_populates_core_metrics_promptly() {
        let svc = PerfMonitorService::start(|| {});
        svc.sync_demand(PerfSampleDemand {
            enabled: true,
            panel_open: true,
            capsule_metrics: vec![],
            traffic_period_days: 0,
        });
        let deadline = std::time::Instant::now() + Duration::from_secs(4);
        while svc.sample_count() < 2 && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(25));
        }
        assert!(
            svc.sample_count() >= 2,
            "展开性能面板后应在 4 秒内完成至少两轮采样且不得被 WinRT 累计流量查询阻塞"
        );
        #[cfg(windows)]
        {
            let snap = svc.snapshot();
            assert!(snap.cpu_cores > 0, "应采集到有效逻辑核心数");
            assert!(snap.cpu_pct.is_some(), "两轮采样后应产出实时 CPU 占比");
            assert!(snap.ram_pct.is_some(), "应采集到实时内存占用");
            assert!(snap.disk_used_pct.is_some(), "展开态应采集系统盘占用");
            assert!(!snap.top_processes.is_empty(), "展开态应采集活跃进程列表");
        }
    }

    #[test]
    fn cpu_multi_group_delta_gpu_virtual_filter_and_honest_formatting_work() {
        // kernel=1000(含 idle=400), user=200 => total=1200, busy=800 => 66.67%
        let pct = compute_cpu_busy_pct((1000, 2000, 500), (1400, 3000, 700)).unwrap();
        assert!((pct - 66.666).abs() < 0.1);
        assert!(compute_cpu_busy_pct((100, 200, 300), (100, 200, 300)).is_none());

        assert!(is_virtual_display_adapter("Microsoft Basic Render Driver", false));
        assert!(is_virtual_display_adapter("Parsec Virtual Display Adapter", false));
        assert!(is_virtual_display_adapter("Any Adapter", true));
        assert!(!is_virtual_display_adapter("NVIDIA GeForce RTX 4070", false));

        let mut luids = HashSet::new();
        luids.insert("luid_0x00000000_0x00010a2b".into());
        let gpu = aggregate_gpu_engine_samples(
            &[
                ("pid_100_luid_0x00000000_0x00010a2b_phys_0_eng_0_engtype_3D", 14.5),
                ("pid_200_luid_0x00000000_0x00010a2b_phys_0_eng_0_engtype_3D", 23.5),
                ("pid_300_luid_0x00000000_0x00010a2b_phys_0_eng_1_engtype_Copy", 9.0),
                // 虚拟适配器 LUID 必须被过滤
                ("pid_400_luid_0x00000000_0x00099999_phys_0_eng_0_engtype_3D", 98.0),
            ],
            &luids,
        );
        assert_eq!(gpu, Some(38.0));

        // 不可读温度/功耗必须诚实显示 `--`，绝不编造估值
        let empty = PerfSnapshot::default();
        assert_eq!(
            empty.format_capsule_pill(PerfMetricKind::Temp),
            CapsulePerfText::Single {
                label: "TMP",
                value: "--".into(),
                level_01: None,
            }
        );
        assert_eq!(
            empty.format_capsule_pill(PerfMetricKind::Power),
            CapsulePerfText::Single {
                label: "PWR",
                value: "--".into(),
                level_01: None,
            }
        );

        // 网速垂直堆叠：上传在上、下载在下
        let net_snap = PerfSnapshot {
            net_up_bps: Some(128.0 * 1024.0),
            net_down_bps: Some(2.5 * 1024.0 * 1024.0),
            ..Default::default()
        };
        assert_eq!(
            net_snap.format_capsule_pill(PerfMetricKind::Net),
            CapsulePerfText::NetStacked {
                up: "↑128K".into(),
                down: "↓2.5M".into(),
            }
        );

        let mut list = vec![
            PerfMetricKind::Cpu,
            PerfMetricKind::Cpu,
            PerfMetricKind::Net,
            PerfMetricKind::Gpu,
        ];
        sanitize_capsule_perf_metrics(&mut list);
        assert_eq!(list, vec![PerfMetricKind::Cpu, PerfMetricKind::Net]);
    }

    #[test]
    fn gpu_engine_details_and_process_grouping_work_accurately() {
        let mut luids = HashSet::new();
        luids.insert("luid_0x00000000_0x00010a2b".into());
        let (peak, engines, per_pid) = aggregate_gpu_engine_details(
            &[
                ("pid_100_luid_0x00000000_0x00010a2b_phys_0_eng_0_engtype_3D", 15.0),
                ("pid_200_luid_0x00000000_0x00010a2b_phys_0_eng_0_engtype_3D", 25.0),
                ("pid_100_luid_0x00000000_0x00010a2b_phys_0_eng_1_engtype_VideoDecode", 32.0),
                ("pid_400_luid_0x00000000_0x00099999_phys_0_eng_0_engtype_3D", 99.0),
            ],
            &luids,
        );
        assert_eq!(peak, Some(40.0));
        assert_eq!(engines.len(), 2);
        assert_eq!(engines[0].name, "3D");
        assert!((engines[0].pct - 40.0).abs() < 0.01);
        assert_eq!(engines[1].name, "Decode");
        assert!((engines[1].pct - 32.0).abs() < 0.01);
        assert_eq!(per_pid.get(&100), Some(&32.0));
        assert_eq!(per_pid.get(&200), Some(&25.0));
        assert!(!per_pid.contains_key(&400));

        let grouped = group_processes_for_panel(
            vec![
                ProcessPerfItem {
                    pid: 10,
                    name: "chrome.exe".into(),
                    cpu_pct: 4.5,
                    mem_mb: 320.0,
                    gpu_pct: Some(2.0),
                    instance_count: 1,
                },
                ProcessPerfItem {
                    pid: 11,
                    name: "Chrome.exe".into(),
                    cpu_pct: 6.5,
                    mem_mb: 480.0,
                    gpu_pct: Some(5.0),
                    instance_count: 1,
                },
                ProcessPerfItem {
                    pid: 20,
                    name: "code.exe".into(),
                    cpu_pct: 1.0,
                    mem_mb: 1400.0,
                    gpu_pct: None,
                    instance_count: 1,
                },
            ],
            12,
        );
        assert_eq!(grouped.len(), 2);
        assert_eq!(grouped[0].name.to_ascii_lowercase(), "chrome.exe");
        assert_eq!(grouped[0].instance_count, 2);
        assert!((grouped[0].cpu_pct - 11.0).abs() < 0.01);
        assert!((grouped[0].mem_mb - 800.0).abs() < 0.01);
        assert_eq!(grouped[0].gpu_pct, Some(7.0));

        let snap = PerfSnapshot {
            ram_total_gb: Some(32.0),
            ram_cached_gb: Some(8.0),
            ram_commit_used_gb: Some(20.0),
            ram_commit_limit_gb: Some(40.0),
            gpu_vram_used_mb: Some(2048.0),
            gpu_vram_total_mb: Some(8192.0),
            power_history: vec![30.0, 50.0],
            ..Default::default()
        };
        assert!((snap.ram_cached_frac().unwrap() - 0.25).abs() < 0.001);
        assert!((snap.ram_commit_frac().unwrap() - 0.5).abs() < 0.001);
        assert!((snap.gpu_vram_frac().unwrap() - 0.25).abs() < 0.001);
        assert!((snap.power_avg_w().unwrap() - 40.0).abs() < 0.001);
    }
}
