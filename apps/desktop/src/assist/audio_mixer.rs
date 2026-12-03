//! Bolume 风格 Windows WASAPI 按应用调音量与设备天花板保护引擎。
//!
//! - 完整支持三种音量步进算法：`百分比`（线性）、`跟随对数刻度`（-40..0 dB 感知曲线）、`固定 dB`；
//! - 单应用独立音量与静音控制，自动合并同进程多音频会话，并读取实时音频峰值电平表与真实应用图标；
//! - 「调音量时顺手解除静音」按 4 种动作独立开关（音量键 / 应用音量 / 滚轮 / 面板滑条）；
//! - 「音量上限保护」按设备（或全局）设定音量天花板，拖动/滚轮/外部快捷键推高均会被即时钳回上限；
//! - 后台专用 COM 线程按需高频刷新（面板展开约 80ms，收起且启用天花板时约 300ms 看门狗，闲置零 CPU）。

use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};

mod curve;
#[cfg(windows)]
mod platform_win;
#[cfg(test)]
mod tests;

pub use curve::*;

/// 对数刻度下限（dB），对齐 EarTrumpet / Bolume 默认 `-40.0 dB`。
pub const LOG_MIN_DB: f32 = -40.0;
pub const MIN_STEP_PERCENT: u8 = 1;
pub const MAX_STEP_PERCENT: u8 = 20;
pub const MIN_STEP_DB: f32 = 0.5;
pub const MAX_STEP_DB: f32 = 10.0;
pub const MIN_CEILING_PERCENT: u8 = 10;
pub const MAX_CEILING_PERCENT: u8 = 100;

/// 三种音量步进与刻度算法。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VolumeStepAlgorithm {
    /// 线性百分比步进（如 ±5%）。
    #[default]
    Percentage,
    /// 跟随对数刻度（-40..0 dB 感知对数滑条 + 固定 dB 步进）。
    Logarithmic,
    /// 固定 dB 步进（每次按 ±dB 直接缩放幅度，滑条仍按线性百分比直观呈现）。
    FixedDb,
}

impl VolumeStepAlgorithm {
    pub const ALL: [Self; 3] = [Self::Percentage, Self::Logarithmic, Self::FixedDb];

    pub fn label(self) -> &'static str {
        match self {
            Self::Percentage => "百分比",
            Self::Logarithmic => "对数刻度",
            Self::FixedDb => "固定 dB",
        }
    }

    pub fn desc(self) -> &'static str {
        match self {
            Self::Percentage => "按线性百分比固定步进",
            Self::Logarithmic => "按人耳 -40..0 dB 对数曲线调节",
            Self::FixedDb => "每次按固定分贝（dB）增益/衰减",
        }
    }
}

/// 触发音量调节的交互来源（用于精细控制是否顺手解除静音）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum VolumeAdjustSource {
    /// 音量键 / 快捷键。
    VolumeKeys,
    /// 面板内单应用音量条拖动或步进。
    AppVolume,
    /// 鼠标滚轮悬停滚动。
    Wheel,
    /// 主设备面板滑条拖动。
    PanelSlider,
}

/// 「调音量时顺手解除静音」按动作逐个开关配置。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct UnmuteOnAdjustConfig {
    /// 音量键调节时顺手解除静音。
    pub volume_keys: bool,
    /// 调整单个应用音量时顺手解除该应用静音。
    pub app_volume: bool,
    /// 滚轮滚动调音量时顺手解除静音。
    pub wheel: bool,
    /// 拖动面板主滑条时顺手解除静音。
    pub panel_slider: bool,
}

impl Default for UnmuteOnAdjustConfig {
    fn default() -> Self {
        Self {
            volume_keys: true,
            app_volume: true,
            wheel: true,
            panel_slider: true,
        }
    }
}

impl UnmuteOnAdjustConfig {
    pub fn allows(&self, src: VolumeAdjustSource) -> bool {
        match src {
            VolumeAdjustSource::VolumeKeys => self.volume_keys,
            VolumeAdjustSource::AppVolume => self.app_volume,
            VolumeAdjustSource::Wheel => self.wheel,
            VolumeAdjustSource::PanelSlider => self.panel_slider,
        }
    }
}

/// 单台音频输出设备的音量天花板保护规则。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DeviceVolumeCeiling {
    /// 目标 Windows 音频端点 ID；空字符串表示对所有播放设备生效。
    pub device_id: String,
    /// 仅用于设置展示的友好设备名。
    pub device_name: String,
    /// 上限百分比（10..=100）。
    pub max_percent: u8,
    pub enabled: bool,
}

impl Default for DeviceVolumeCeiling {
    fn default() -> Self {
        Self {
            device_id: String::new(),
            device_name: "全部播放设备".to_string(),
            max_percent: 80,
            enabled: false,
        }
    }
}

impl DeviceVolumeCeiling {
    pub fn sanitized_limit(&self) -> f32 {
        f32::from(self.max_percent.clamp(MIN_CEILING_PERCENT, MAX_CEILING_PERCENT)) / 100.0
    }
}

/// 持久化在 `Settings.toolbox.volume` 中的按应用调音量配置。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct VolumeMixerConfig {
    pub algorithm: VolumeStepAlgorithm,
    /// 百分比算法步进（1..=20，默认 5%）。
    pub step_percent: u8,
    /// 对数刻度算法步进（0.5..=10.0 dB，默认 2.0 dB）。
    pub log_step_db: f32,
    /// 固定 dB 算法步进（0.5..=10.0 dB，默认 2.0 dB）。
    pub fixed_db_step: f32,
    pub unmute: UnmuteOnAdjustConfig,
    /// 各设备（或全局）音量天花板保护列表。
    pub ceilings: Vec<DeviceVolumeCeiling>,
}

impl Default for VolumeMixerConfig {
    fn default() -> Self {
        Self {
            algorithm: VolumeStepAlgorithm::Percentage,
            step_percent: 5,
            log_step_db: 2.0,
            fixed_db_step: 2.0,
            unmute: UnmuteOnAdjustConfig::default(),
            ceilings: Vec::new(),
        }
    }
}

impl VolumeMixerConfig {
    pub fn sanitize(&mut self) {
        self.step_percent = self.step_percent.clamp(MIN_STEP_PERCENT, MAX_STEP_PERCENT);
        if !self.log_step_db.is_finite() {
            self.log_step_db = 2.0;
        }
        self.log_step_db = self.log_step_db.clamp(MIN_STEP_DB, MAX_STEP_DB);
        if !self.fixed_db_step.is_finite() {
            self.fixed_db_step = 2.0;
        }
        self.fixed_db_step = self.fixed_db_step.clamp(MIN_STEP_DB, MAX_STEP_DB);
        for c in &mut self.ceilings {
            c.max_percent = c.max_percent.clamp(MIN_CEILING_PERCENT, MAX_CEILING_PERCENT);
        }
    }

    /// 返回指定播放设备的有效上限（0.10..=1.0）；未启用保护时返回 `None`。
    /// 优先匹配绑定到该 `device_id` 的独立规则，其次回退到全局规则（`device_id == ""`）。
    pub fn ceiling_for(&self, device_id: &str) -> Option<f32> {
        if let Some(exact) = self
            .ceilings
            .iter()
            .find(|c| c.enabled && !c.device_id.is_empty() && c.device_id == device_id)
        {
            return Some(exact.sanitized_limit());
        }
        self.ceilings
            .iter()
            .find(|c| c.enabled && c.device_id.is_empty())
            .map(DeviceVolumeCeiling::sanitized_limit)
    }

    /// 返回指定设备的上限百分比（用于 UI 展示）。
    pub fn ceiling_percent_for(&self, device_id: &str) -> Option<u8> {
        self.ceiling_for(device_id)
            .map(|v| (v * 100.0).round().clamp(10.0, 100.0) as u8)
    }

    /// 是否存在任意生效中的设备上限保护规则（决定后台看门狗是否保持低功耗巡检）。
    pub fn has_any_active_ceiling(&self) -> bool {
        self.ceilings.iter().any(|c| c.enabled && c.max_percent < 100)
    }

    /// 设置或更新某设备的音量上限规则。
    pub fn upsert_ceiling(&mut self, device_id: String, device_name: String, max_percent: u8, enabled: bool) {
        let clamped = max_percent.clamp(MIN_CEILING_PERCENT, MAX_CEILING_PERCENT);
        if let Some(existing) = self.ceilings.iter_mut().find(|c| c.device_id == device_id) {
            existing.device_name = device_name;
            existing.max_percent = clamped;
            existing.enabled = enabled;
        } else {
            self.ceilings.push(DeviceVolumeCeiling {
                device_id,
                device_name,
                max_percent: clamped,
                enabled,
            });
        }
    }
}

// ============================================================================
// 跨线程纯数据快照模型（不含任何 COM 指针）
// ============================================================================

#[derive(Clone, Debug, PartialEq)]
pub struct AudioDeviceSnapshot {
    pub id: String,
    pub full_name: String,
    pub title: String,
    pub subtitle: String,
    pub is_default: bool,
    /// 真实标量音量（0.0..=1.0）。
    pub volume: f32,
    pub muted: bool,
    /// 实时音频输出峰值电平（0.0..=1.0）。
    pub peak: f32,
}

/// 缓存提取的 32×32 RGBA 应用图标像素（用于 egui 纹理上传）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppIconRgba {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AudioAppSession {
    /// 所属音频输出设备 ID（支持同时调音默认多媒体设备与通信/免提设备上的应用，如微信通话 + 音乐 + 网页视频）。
    pub device_id: String,
    /// 若该应用运行在非当前主设备的其他活动输出端（如蓝牙免提通话端），显示简短设备标签。
    pub device_tag: Option<String>,
    /// 进程/应用唯一聚合键（小写 exe 完整路径或 `"__system_sounds__"`）。
    pub app_key: String,
    pub display_name: String,
    pub exe_path: Option<PathBuf>,
    pub is_system: bool,
    /// 真实标量音量（0.0..=1.0）。
    pub volume: f32,
    pub muted: bool,
    /// 实时峰值电平（0.0..=1.0）。
    pub peak: f32,
    /// 该应用当前聚合的底层音频会话数量。
    pub session_count: usize,
    /// 是否正在活跃输出音频（`AudioSessionStateActive`）。
    pub active: bool,
    /// 可选缓存的应用图标。
    pub icon: Option<Arc<AppIconRgba>>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct AudioMixerSnapshot {
    pub devices: Vec<AudioDeviceSnapshot>,
    pub active_device_id: Option<String>,
    pub apps: Vec<AudioAppSession>,
    pub available: bool,
}

impl AudioMixerSnapshot {
    pub fn active_device(&self) -> Option<&AudioDeviceSnapshot> {
        if let Some(id) = self.active_device_id.as_deref() {
            if let Some(d) = self.devices.iter().find(|d| d.id == id) {
                return Some(d);
            }
        }
        self.devices
            .iter()
            .find(|d| d.is_default)
            .or_else(|| self.devices.first())
    }
}

/// 发送给后台 WASAPI 引擎的非阻塞控制命令。
#[derive(Clone, Debug)]
pub enum AudioMixerCommand {
    SetMasterVolume {
        device_id: String,
        scalar: f32,
        source: VolumeAdjustSource,
    },
    StepMasterVolume {
        device_id: String,
        direction: i32,
        source: VolumeAdjustSource,
    },
    ToggleMasterMute {
        device_id: String,
    },
    SelectViewDevice {
        device_id: String,
    },
    SetDefaultDevice {
        device_id: String,
    },
    SetAppVolume {
        device_id: String,
        app_key: String,
        scalar: f32,
        source: VolumeAdjustSource,
    },
    StepAppVolume {
        device_id: String,
        app_key: String,
        direction: i32,
        source: VolumeAdjustSource,
    },
    ToggleAppMute {
        device_id: String,
        app_key: String,
    },
    UpdateConfig(VolumeMixerConfig),
    SetUiVisible(bool),
    RefreshNow,
}

/// 按应用调音量后台服务句柄（无锁读快照 + 非阻塞派发命令 + 优雅停止）。
pub struct AudioMixerService {
    snapshot: Arc<Mutex<Arc<AudioMixerSnapshot>>>,
    tx: mpsc::Sender<AudioMixerCommand>,
    stop: Arc<AtomicBool>,
    enabled: Arc<AtomicBool>,
    ui_visible: Arc<AtomicBool>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl AudioMixerService {
    pub fn start(
        initial_config: VolumeMixerConfig,
        initial_enabled: bool,
        on_update: impl Fn() + Send + Sync + 'static,
    ) -> Self {
        let snapshot = Arc::new(Mutex::new(Arc::new(AudioMixerSnapshot::default())));
        let (tx, rx) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let enabled = Arc::new(AtomicBool::new(initial_enabled));
        let ui_visible = Arc::new(AtomicBool::new(false));

        let snap_bg = snapshot.clone();
        let stop_bg = stop.clone();
        let enabled_bg = enabled.clone();
        let vis_bg = ui_visible.clone();
        let handle = std::thread::Builder::new()
            .name("pawkit-audio-mixer".into())
            .spawn(move || {
                #[cfg(windows)]
                platform_win::worker_loop(
                    initial_config,
                    rx,
                    snap_bg,
                    stop_bg,
                    enabled_bg,
                    vis_bg,
                    on_update,
                );
                #[cfg(not(windows))]
                {
                    let _ = (initial_config, rx, snap_bg, stop_bg, enabled_bg, vis_bg, on_update);
                }
            })
            .ok();

        Self {
            snapshot,
            tx,
            stop,
            enabled,
            ui_visible,
            handle,
        }
    }

    pub fn snapshot(&self) -> Arc<AudioMixerSnapshot> {
        self.snapshot
            .lock()
            .map(|g| g.clone())
            .unwrap_or_else(|_| Arc::new(AudioMixerSnapshot::default()))
    }

    pub fn set_enabled(&self, enabled: bool) {
        if self.enabled.swap(enabled, Ordering::Relaxed) != enabled {
            if !enabled {
                self.ui_visible.store(false, Ordering::Relaxed);
            }
            let _ = self.tx.send(AudioMixerCommand::RefreshNow);
        }
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled.load(Ordering::Relaxed)
    }

    pub fn send(&self, cmd: AudioMixerCommand) {
        if let AudioMixerCommand::SetUiVisible(vis) = cmd {
            let eff = vis && self.enabled.load(Ordering::Relaxed);
            if self.ui_visible.swap(eff, Ordering::Relaxed) == eff {
                return;
            }
            let _ = self.tx.send(AudioMixerCommand::SetUiVisible(eff));
            return;
        }
        let _ = self.tx.send(cmd);
    }

    pub fn set_ui_visible(&self, visible: bool) {
        self.send(AudioMixerCommand::SetUiVisible(visible));
    }

    pub fn update_config(&self, cfg: VolumeMixerConfig) {
        self.send(AudioMixerCommand::UpdateConfig(cfg));
    }
}

impl Drop for AudioMixerService {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        let _ = self.tx.send(AudioMixerCommand::SetUiVisible(false));
        let _ = self.handle.take();
    }
}
