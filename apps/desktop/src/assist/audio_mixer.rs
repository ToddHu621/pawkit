//! Bolume 风格 Windows WASAPI 按应用调音量与设备天花板保护引擎。
//!
//! - 完整支持三种音量步进算法：`百分比`（线性）、`跟随对数刻度`（-40..0 dB 感知曲线）、`固定 dB`；
//! - 单应用独立音量与静音控制，自动合并同进程多音频会话，并读取实时音频峰值电平表与真实应用图标；
//! - 「调音量时顺手解除静音」按 4 种动作独立开关（音量键 / 应用音量 / 滚轮 / 面板滑条）；
//! - 「音量上限保护」按设备（或全局）设定音量天花板，拖动/滚轮/外部快捷键推高均会被即时钳回上限；
//! - 后台专用 COM 线程按需高频刷新（面板展开约 80ms，收起且启用天花板时约 300ms 看门狗，闲置零 CPU）。

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;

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
// 纯数学音量曲线与步进算法（完整对齐 Bolume / EarTrumpet 语义）
// ============================================================================

/// 线性幅度（0..1）→ 分贝（dB）：`20 * log10(v)`。
#[inline]
pub fn amplitude_to_db(amplitude: f32) -> f32 {
    20.0 * amplitude.max(1e-7).log10()
}

/// 分贝（dB）→ 线性幅度（0..1）：`10^(dB / 20)`。
#[inline]
pub fn db_to_amplitude(db: f32) -> f32 {
    10f32.powf(db / 20.0).clamp(0.0, 1.0)
}

/// 线性幅度（0..1）→ 对数刻度滑条位置（0..1），对应 `1 + dB / -LOG_MIN_DB`。
pub fn to_log_display(amplitude: f32) -> f32 {
    if amplitude <= 0.0005 {
        return 0.0;
    }
    (1.0 + amplitude_to_db(amplitude) / -LOG_MIN_DB).clamp(0.0, 1.0)
}

/// 对数刻度滑条位置（0..1）→ 线性幅度（0..1）。拉至最底视为 0.0 静音。
pub fn from_log_display(display: f32) -> f32 {
    let d = display.clamp(0.0, 1.0);
    if d <= 0.0005 {
        return 0.0;
    }
    let db = LOG_MIN_DB * (1.0 - d);
    db_to_amplitude(db)
}

/// 将真实标量音量（0..1）映射为当前算法下的滑条位置（0..1）。
pub fn scalar_to_slider(scalar: f32, algo: VolumeStepAlgorithm) -> f32 {
    let s = scalar.clamp(0.0, 1.0);
    match algo {
        VolumeStepAlgorithm::Logarithmic => to_log_display(s),
        VolumeStepAlgorithm::Percentage | VolumeStepAlgorithm::FixedDb => s,
    }
}

/// 将滑条位置（0..1）映射为真实标量音量（0..1），并严格受限于设备上限天花板。
pub fn slider_to_scalar(pos: f32, algo: VolumeStepAlgorithm, ceiling: Option<f32>) -> f32 {
    let raw = match algo {
        VolumeStepAlgorithm::Logarithmic => from_log_display(pos),
        VolumeStepAlgorithm::Percentage | VolumeStepAlgorithm::FixedDb => pos.clamp(0.0, 1.0),
    };
    clamp_to_ceiling(raw, ceiling)
}

/// 钳制音量不超过设备上限天花板。
#[inline]
pub fn clamp_to_ceiling(scalar: f32, ceiling: Option<f32>) -> f32 {
    let upper = ceiling.map_or(1.0, |c| c.clamp(0.10, 1.0));
    scalar.clamp(0.0, upper)
}

/// 按所选算法（百分比 / 跟随对数刻度 / 固定 dB）与步进计算下一档标量音量，并严格受限于设备上限。
pub fn step_scalar_volume(
    current: f32,
    direction: i32,
    cfg: &VolumeMixerConfig,
    ceiling: Option<f32>,
) -> f32 {
    let dir = direction.signum() as f32;
    if dir == 0.0 {
        return clamp_to_ceiling(current, ceiling);
    }
    let cur = current.clamp(0.0, 1.0);
    let next = match cfg.algorithm {
        VolumeStepAlgorithm::Percentage => {
            let step = f32::from(cfg.step_percent.clamp(MIN_STEP_PERCENT, MAX_STEP_PERCENT)) / 100.0;
            (cur + dir * step).clamp(0.0, 1.0)
        }
        VolumeStepAlgorithm::Logarithmic => {
            let step_db = cfg.log_step_db.clamp(MIN_STEP_DB, MAX_STEP_DB);
            let disp = to_log_display(cur);
            let delta = dir * (step_db / -LOG_MIN_DB);
            from_log_display(disp + delta)
        }
        VolumeStepAlgorithm::FixedDb => {
            let step_db = cfg.fixed_db_step.clamp(MIN_STEP_DB, MAX_STEP_DB);
            if cur <= 0.0005 {
                if dir > 0.0 {
                    db_to_amplitude((LOG_MIN_DB + step_db).min(0.0))
                } else {
                    0.0
                }
            } else {
                let db = amplitude_to_db(cur);
                let next_db = db + dir * step_db;
                if next_db <= LOG_MIN_DB - 0.05 {
                    0.0
                } else if next_db >= -0.05 {
                    1.0
                } else {
                    db_to_amplitude(next_db)
                }
            }
        }
    };
    clamp_to_ceiling(next, ceiling)
}

/// 格式化音量读数文字：
/// - 百分比模式显示 `49%`；
/// - 对数刻度与固定 dB 模式在有声音时同时可显示简洁百分比或 dB 读数（`format_volume_readout`）。
pub fn format_volume_readout(scalar: f32, algo: VolumeStepAlgorithm) -> String {
    let s = scalar.clamp(0.0, 1.0);
    match algo {
        VolumeStepAlgorithm::Percentage => format!("{}%", (s * 100.0).round() as u32),
        VolumeStepAlgorithm::Logarithmic | VolumeStepAlgorithm::FixedDb => {
            if s <= 0.0005 {
                "-∞ dB".to_string()
            } else {
                let mut db = amplitude_to_db(s);
                if db > -0.05 {
                    db = 0.0;
                }
                format!("{db:.1}dB")
            }
        }
    }
}

/// 将 Windows 完整设备友好名（如 `"扬声器 (Realtek USB Audio)"`）拆为 `(设备名, 驱动/接口副标题)`。
pub fn split_device_friendly_name(full: &str) -> (String, String) {
    let t = full.trim();
    if let Some(open) = t.find(" (") {
        let head = t[..open].trim();
        let rest = t[open + 1..].trim();
        if !head.is_empty() && rest.starts_with('(') && rest.ends_with(')') {
            return (head.to_string(), rest.to_string());
        }
    }
    (
        if t.is_empty() {
            "音频输出设备".to_string()
        } else {
            t.to_string()
        },
        String::new(),
    )
}

/// 从设备副标题（如 `"(2- Realtek(R) Audio)"`、`"(ToDesk Virtual Audio)"`、`"(Hands-Free AG Audio)"`）
/// 提取简短辨识标签，避免多台同名「扬声器 / 耳机」混音时无法区分。
pub fn short_device_adapter_tag(subtitle: &str) -> Option<String> {
    let inner = subtitle
        .trim()
        .trim_start_matches('(')
        .trim_end_matches(')')
        .trim();
    if inner.is_empty() {
        return None;
    }
    let cleaned = inner
        .trim_start_matches(|c: char| c.is_ascii_digit() || c == '-' || c == ' ')
        .trim();
    let token = cleaned
        .split(|c: char| c.is_whitespace() || c == '(' || c == ')')
        .find(|seg| !seg.is_empty())?;
    let lower = token.to_ascii_lowercase();
    if lower.contains("hands-free") || lower.contains("hfp") {
        return Some("免提".to_string());
    }
    Some(token.chars().take(10).collect())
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
                platform::worker_loop(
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

// ============================================================================
// Windows Core Audio WASAPI + IPolicyConfig + 进程图标提取实现
// ============================================================================

#[cfg(windows)]
mod platform {
    use super::*;
    use std::ffi::c_void;
    use std::marker::PhantomData;
    use windows::{
        core::{GUID, HRESULT, IUnknown, Interface, PCWSTR, PWSTR},
        Win32::{
            Foundation::{CloseHandle, RPC_E_CHANGED_MODE, S_OK},
            Graphics::Gdi::{
                CreateCompatibleDC, DeleteDC, DeleteObject, GetDIBits, GetObjectW, BITMAP,
                BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS,
            },
            Media::Audio::{
                eCommunications, eConsole, eMultimedia, eRender, AudioSessionStateActive,
                AudioSessionStateExpired, ERole, IAudioSessionControl2, IAudioSessionManager2,
                IMMDevice, IMMDeviceEnumerator, ISimpleAudioVolume, MMDeviceEnumerator,
                DEVICE_STATE_ACTIVE,
                Endpoints::{IAudioEndpointVolume, IAudioMeterInformation},
            },
            System::{
                Com::{
                    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL,
                    COINIT_MULTITHREADED, STGM_READ,
                },
                Threading::{
                    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
                    PROCESS_QUERY_LIMITED_INFORMATION,
                },
            },
            UI::{
                Shell::{
                    PropertiesSystem::PROPERTYKEY, SHGetFileInfoW, SHFILEINFOW, SHGFI_ICON,
                    SHGFI_LARGEICON,
                },
                WindowsAndMessaging::{DestroyIcon, GetIconInfo, ICONINFO},
            },
        },
    };

    // PKEY_Device_FriendlyName {a45c254e-df1c-4efd-8020-67d146a850e0}, pid 14
    const PKEY_DEVICE_FRIENDLY_NAME: PROPERTYKEY = PROPERTYKEY {
        fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0),
        pid: 14,
    };

    pub(super) const SYSTEM_SOUNDS_KEY: &str = "__system_sounds__";
    const ICON_CACHE_MAX: usize = 64;

    struct ComScope {
        uninit: bool,
        _not_send: PhantomData<*mut ()>,
    }

    impl ComScope {
        fn enter() -> Option<Self> {
            let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            if hr.is_ok() {
                Some(Self {
                    uninit: true,
                    _not_send: PhantomData,
                })
            } else if hr == RPC_E_CHANGED_MODE {
                Some(Self {
                    uninit: false,
                    _not_send: PhantomData,
                })
            } else {
                None
            }
        }
    }

    impl Drop for ComScope {
        fn drop(&mut self) {
            if self.uninit {
                unsafe { CoUninitialize() };
            }
        }
    }

    // ------------------------------------------------------------------------
    // IPolicyConfig (用于一键切换 Windows 默认音频输出设备)
    // ------------------------------------------------------------------------
    const CLSID_POLICY_CONFIG_CLIENT: GUID =
        GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);
    const IID_IPOLICY_CONFIG: GUID = GUID::from_u128(0xf8679f50_850a_41cf_9c72_430f290290c8);

    type FnQueryInterface =
        unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT;
    type FnAddRef = unsafe extern "system" fn(*mut c_void) -> u32;
    type FnRelease = unsafe extern "system" fn(*mut c_void) -> u32;
    type FnSetDefaultEndpoint =
        unsafe extern "system" fn(*mut c_void, *const u16, ERole) -> HRESULT;

    #[repr(C)]
    struct PolicyConfigVtbl {
        query_interface: FnQueryInterface,
        _add_ref: FnAddRef,
        release: FnRelease,
        _unused: [*const c_void; 10],
        set_default_endpoint: FnSetDefaultEndpoint,
    }

    struct PolicyConfig {
        raw: *mut c_void,
        vtbl: *const PolicyConfigVtbl,
    }

    impl PolicyConfig {
        fn new() -> Option<Self> {
            unsafe {
                let unknown: IUnknown =
                    CoCreateInstance(&CLSID_POLICY_CONFIG_CLIENT, None, CLSCTX_ALL).ok()?;
                let src = unknown.as_raw();
                let src_vtbl = *(src as *mut *const PolicyConfigVtbl);
                let mut raw: *mut c_void = std::ptr::null_mut();
                let hr = ((*src_vtbl).query_interface)(src, &IID_IPOLICY_CONFIG, &mut raw);
                if hr.is_err() || raw.is_null() {
                    return None;
                }
                let vtbl = *(raw as *mut *const PolicyConfigVtbl);
                Some(Self { raw, vtbl })
            }
        }

        fn set_default_all_roles(&self, device_id: &str) {
            let mut wide: Vec<u16> = device_id.encode_utf16().collect();
            wide.push(0);
            unsafe {
                for role in [eConsole, eMultimedia, eCommunications] {
                    let _ = ((*self.vtbl).set_default_endpoint)(self.raw, wide.as_ptr(), role);
                }
            }
        }
    }

    impl Drop for PolicyConfig {
        fn drop(&mut self) {
            if !self.raw.is_null() {
                unsafe { ((*self.vtbl).release)(self.raw) };
                self.raw = std::ptr::null_mut();
            }
        }
    }

    fn owned_pwstr(ptr: PWSTR) -> Option<String> {
        let s = unsafe { ptr.to_string().ok() };
        unsafe { CoTaskMemFree(Some(ptr.0.cast())) };
        s
    }

    fn device_id(dev: &IMMDevice) -> Option<String> {
        owned_pwstr(unsafe { dev.GetId().ok()? })
    }

    fn device_friendly_name(dev: &IMMDevice) -> String {
        unsafe {
            let Ok(store) = dev.OpenPropertyStore(STGM_READ) else {
                return String::new();
            };
            let Ok(val) = store.GetValue(&PKEY_DEVICE_FRIENDLY_NAME) else {
                return String::new();
            };
            val.to_string().trim().to_owned()
        }
    }

    fn query_process_path(pid: u32) -> Option<PathBuf> {
        if pid == 0 {
            return None;
        }
        unsafe {
            let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
            let mut buf = [0u16; 1024];
            let mut len = buf.len() as u32;
            let ok = QueryFullProcessImageNameW(
                handle,
                PROCESS_NAME_WIN32,
                PWSTR(buf.as_mut_ptr()),
                &mut len,
            )
            .is_ok();
            let _ = CloseHandle(handle);
            if !ok || len == 0 {
                return None;
            }
            Some(PathBuf::from(String::from_utf16_lossy(&buf[..len as usize])))
        }
    }

    pub(super) fn friendly_app_name(exe_path: Option<&PathBuf>, session_display: &str) -> String {
        if let Some(stem) = exe_path.and_then(|p| p.file_stem()).and_then(|s| s.to_str()) {
            let lower = stem.to_ascii_lowercase();
            let mapped = match lower.as_str() {
                "wechat" | "weixin" => Some("微信"),
                "wechatappex" => Some("微信内页"),
                "wxwork" | "wecom" => Some("企业微信"),
                "qq" | "tim" => Some("QQ"),
                "dingtalk" => Some("钉钉"),
                "feishu" | "lark" => Some("飞书"),
                "wemeetapp" => Some("腾讯会议"),
                "zoom" => Some("Zoom"),
                "qqmusic" => Some("QQ音乐"),
                "cloudmusic" => Some("网易云音乐"),
                "kugou" => Some("酷狗音乐"),
                "kuwo" => Some("酷我音乐"),
                "qishui" | "sodamusic" => Some("汽水音乐"),
                "lx-music-desktop" => Some("落雪音乐"),
                "yesplaymusic" => Some("YesPlayMusic"),
                "spotify" => Some("Spotify"),
                "applemusic" => Some("Apple Music"),
                "chrome" => Some("Chrome"),
                "msedge" => Some("Edge"),
                "firefox" => Some("Firefox"),
                "brave" => Some("Brave"),
                "opera" => Some("Opera"),
                "arc" => Some("Arc"),
                "360chrome" | "360chromex" | "360se" => Some("360 浏览器"),
                "quark" => Some("夸克"),
                "bilibili" => Some("哔哩哔哩"),
                "douyin" => Some("抖音"),
                "potplayermini64" | "potplayermini" => Some("PotPlayer"),
                "vlc" => Some("VLC"),
                "discord" => Some("Discord"),
                "telegram" => Some("Telegram"),
                "obs64" | "obs32" => Some("OBS"),
                "steam" | "steamwebhelper" => Some("Steam"),
                "pawkit" => Some("小兜 Pawkit"),
                _ => None,
            };
            if let Some(name) = mapped {
                return name.to_string();
            }
        }
        let trimmed = session_display.trim();
        if !trimmed.is_empty() && !trimmed.starts_with('@') {
            return trimmed.to_string();
        }
        if let Some(stem) = exe_path.and_then(|p| p.file_stem()).and_then(|s| s.to_str()) {
            let mut chars = stem.chars();
            if let Some(first) = chars.next() {
                return format!("{}{}", first.to_uppercase(), chars.as_str());
            }
            return stem.to_string();
        }
        "未知应用".to_string()
    }

    /// 提取可执行文件 32×32 RGBA 图标（所有 HICON / HBITMAP / HDC 均严格清理，绝不泄漏 GDI 句柄）。
    fn extract_exe_icon(path: &PathBuf) -> Option<Arc<AppIconRgba>> {
        let mut wide: Vec<u16> = path.as_os_str().to_string_lossy().encode_utf16().collect();
        wide.push(0);
        unsafe {
            let mut info = SHFILEINFOW::default();
            let res = SHGetFileInfoW(
                PCWSTR(wide.as_ptr()),
                Default::default(),
                Some(&mut info),
                std::mem::size_of::<SHFILEINFOW>() as u32,
                SHGFI_ICON | SHGFI_LARGEICON,
            );
            if res == 0 || info.hIcon.is_invalid() {
                return None;
            }
            let hicon = info.hIcon;
            let mut icon_info = ICONINFO::default();
            if GetIconInfo(hicon, &mut icon_info).is_err() {
                let _ = DestroyIcon(hicon);
                return None;
            }
            let color_bmp = icon_info.hbmColor;
            let mask_bmp = icon_info.hbmMask;
            let mut result = None;

            if !color_bmp.is_invalid() {
                let mut bm = BITMAP::default();
                if GetObjectW(
                    color_bmp,
                    std::mem::size_of::<BITMAP>() as i32,
                    Some((&mut bm as *mut BITMAP).cast()),
                ) > 0
                    && bm.bmWidth > 0
                    && bm.bmHeight > 0
                    && bm.bmWidth <= 128
                    && bm.bmHeight <= 128
                {
                    let w = bm.bmWidth as u32;
                    let h = bm.bmHeight as u32;
                    let hdc = CreateCompatibleDC(None);
                    if !hdc.is_invalid() {
                        let mut bmi = BITMAPINFO::default();
                        bmi.bmiHeader = BITMAPINFOHEADER {
                            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                            biWidth: w as i32,
                            biHeight: -(h as i32), // top-down
                            biPlanes: 1,
                            biBitCount: 32,
                            biCompression: BI_RGB.0,
                            ..Default::default()
                        };
                        let mut buf = vec![0u8; (w * h * 4) as usize];
                        let lines = GetDIBits(
                            hdc,
                            color_bmp,
                            0,
                            h,
                            Some(buf.as_mut_ptr().cast()),
                            &mut bmi,
                            DIB_RGB_COLORS,
                        );
                        let _ = DeleteDC(hdc);
                        if lines > 0 {
                            let mut any_alpha = false;
                            for px in buf.chunks_exact_mut(4) {
                                px.swap(0, 2); // BGRA -> RGBA
                                if px[3] != 0 {
                                    any_alpha = true;
                                }
                            }
                            if !any_alpha {
                                for px in buf.chunks_exact_mut(4) {
                                    if px[0] != 0 || px[1] != 0 || px[2] != 0 {
                                        px[3] = 255;
                                    }
                                }
                            }
                            result = Some(Arc::new(AppIconRgba {
                                width: w,
                                height: h,
                                rgba: buf,
                            }));
                        }
                    }
                }
            }

            if !color_bmp.is_invalid() {
                let _ = DeleteObject(color_bmp);
            }
            if !mask_bmp.is_invalid() {
                let _ = DeleteObject(mask_bmp);
            }
            let _ = DestroyIcon(hicon);
            result
        }
    }

    fn find_device(enumerator: &IMMDeviceEnumerator, target_id: &str) -> Option<IMMDevice> {
        unsafe {
            if !target_id.is_empty() {
                let mut wide: Vec<u16> = target_id.encode_utf16().collect();
                wide.push(0);
                if let Ok(dev) = enumerator.GetDevice(PCWSTR(wide.as_ptr())) {
                    return Some(dev);
                }
            }
            enumerator.GetDefaultAudioEndpoint(eRender, eMultimedia).ok()
        }
    }

    /// 遍历指定设备的全部非过期音频会话，并提取与 `target_app_key` 匹配的 `(是否活跃, ISimpleAudioVolume)` 集合。
    fn collect_app_volumes(
        device: &IMMDevice,
        target_app_key: &str,
    ) -> Vec<(bool, ISimpleAudioVolume)> {
        let mut out = Vec::new();
        unsafe {
            let Ok(mgr) = device.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) else {
                return out;
            };
            let Ok(list) = mgr.GetSessionEnumerator() else {
                return out;
            };
            for idx in 0..list.GetCount().unwrap_or(0) {
                let Ok(ctrl) = list.GetSession(idx) else {
                    continue;
                };
                let state = ctrl.GetState().unwrap_or(AudioSessionStateExpired);
                if state == AudioSessionStateExpired {
                    continue;
                }
                let Ok(ctrl2) = ctrl.cast::<IAudioSessionControl2>() else {
                    continue;
                };
                let pid = ctrl2.GetProcessId().unwrap_or(0);
                // 关键：IsSystemSoundsSession() 返回 S_OK 才是系统声音，返回 S_FALSE(非错误!) 表示普通应用会话！
                let is_sys = ctrl2.IsSystemSoundsSession() == S_OK || pid == 0;
                let key = if is_sys {
                    SYSTEM_SOUNDS_KEY.to_string()
                } else {
                    query_process_path(pid)
                        .map(|p| p.to_string_lossy().to_ascii_lowercase())
                        .unwrap_or_else(|| format!("pid:{pid}"))
                };
                if key == target_app_key {
                    if let Ok(vol) = ctrl.cast::<ISimpleAudioVolume>() {
                        out.push((state == AudioSessionStateActive, vol));
                    }
                }
            }
        }
        out
    }

    /// 对所有活动播放设备巡检并硬钳制音量天花板保护（任何外部推高立即压回上限）。
    fn enforce_all_ceilings(
        enumerator: &IMMDeviceEnumerator,
        cfg: &VolumeMixerConfig,
        prev_master: &mut HashMap<String, (f32, bool)>,
    ) {
        let need_ceiling = cfg.has_any_active_ceiling();
        let track_keys_unmute = cfg.unmute.volume_keys;
        if !need_ceiling && !track_keys_unmute {
            return;
        }
        unsafe {
            let Ok(collection) = enumerator.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE) else {
                return;
            };
            for i in 0..collection.GetCount().unwrap_or(0) {
                let Ok(dev) = collection.Item(i) else {
                    continue;
                };
                let Some(id) = device_id(&dev) else {
                    continue;
                };
                let Ok(ep) = dev.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) else {
                    continue;
                };
                let Ok(vol) = ep.GetMasterVolumeLevelScalar() else {
                    continue;
                };
                let muted = ep.GetMute().map(|b| b.as_bool()).unwrap_or(false);

                // 外部音量键在静音态微调音量时的顺手解除静音处理
                if let Some(&(prev_vol, prev_muted)) = prev_master.get(&id) {
                    if prev_muted
                        && muted
                        && (vol - prev_vol).abs() > 0.005
                        && cfg.unmute.allows(VolumeAdjustSource::VolumeKeys)
                    {
                        let _ = ep.SetMute(false, std::ptr::null());
                    }
                }

                let mut effective_vol = vol;
                if let Some(cap) = cfg.ceiling_for(&id) {
                    if vol > cap + 0.002 {
                        let _ = ep.SetMasterVolumeLevelScalar(cap, std::ptr::null());
                        effective_vol = cap;
                    }
                }
                let final_muted = ep.GetMute().map(|b| b.as_bool()).unwrap_or(muted);
                prev_master.insert(id, (effective_vol, final_muted));
            }
        }
    }

    fn poll_snapshot(
        enumerator: &IMMDeviceEnumerator,
        selected_device_id: &Option<String>,
        cfg: &VolumeMixerConfig,
        icon_cache: &mut HashMap<String, Option<Arc<AppIconRgba>>>,
    ) -> AudioMixerSnapshot {
        let mut snap = AudioMixerSnapshot {
            available: true,
            ..Default::default()
        };
        unsafe {
            let default_id = enumerator
                .GetDefaultAudioEndpoint(eRender, eMultimedia)
                .ok()
                .and_then(|d| device_id(&d));

            let Ok(collection) = enumerator.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE) else {
                return snap;
            };
            let mut active_dev_id: Option<String> = None;
            let mut all_devices: Vec<(String, String, String, IMMDevice)> = Vec::new();
            let count = collection.GetCount().unwrap_or(0);
            for i in 0..count {
                let Ok(dev) = collection.Item(i) else {
                    continue;
                };
                let Some(id) = device_id(&dev) else {
                    continue;
                };
                let full_name = device_friendly_name(&dev);
                let (title, subtitle) = split_device_friendly_name(&full_name);
                let is_default = default_id.as_deref() == Some(id.as_str());
                let (mut volume, muted) = dev
                    .Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None)
                    .ok()
                    .map(|ep| {
                        let mut v = ep.GetMasterVolumeLevelScalar().unwrap_or(0.0).clamp(0.0, 1.0);
                        if let Some(cap) = cfg.ceiling_for(&id) {
                            if v > cap + 0.002 {
                                let _ = ep.SetMasterVolumeLevelScalar(cap, std::ptr::null());
                                v = cap;
                            }
                        }
                        let m = ep.GetMute().map(|b| b.as_bool()).unwrap_or(false);
                        (v, m)
                    })
                    .unwrap_or((0.0, false));
                volume = volume.clamp(0.0, 1.0);
                let peak = if muted {
                    0.0
                } else {
                    dev.Activate::<IAudioMeterInformation>(CLSCTX_ALL, None)
                        .ok()
                        .and_then(|m| m.GetPeakValue().ok())
                        .unwrap_or(0.0)
                        .clamp(0.0, 1.0)
                };

                let matches_selected = selected_device_id.as_deref() == Some(id.as_str());
                if matches_selected || (active_dev_id.is_none() && is_default) {
                    active_dev_id = Some(id.clone());
                }

                all_devices.push((id.clone(), title.clone(), subtitle.clone(), dev));
                snap.devices.push(AudioDeviceSnapshot {
                    id,
                    full_name,
                    title,
                    subtitle,
                    is_default,
                    volume,
                    muted,
                    peak,
                });
            }

            // 默认设备排最前
            snap.devices.sort_by(|a, b| {
                b.is_default
                    .cmp(&a.is_default)
                    .then_with(|| a.title.cmp(&b.title))
            });

            if active_dev_id.is_none() {
                active_dev_id = snap.devices.first().map(|d| d.id.clone());
            }

            if let Some(primary_id) = active_dev_id {
                snap.active_device_id = Some(primary_id.clone());
                let primary_title = all_devices
                    .iter()
                    .find(|(id, _, _, _)| *id == primary_id)
                    .map(|(_, t, _, _)| t.as_str())
                    .unwrap_or("");
                let mut grouped: HashMap<(String, String), AudioAppSession> = HashMap::new();

                // 同时扫描当前主设备全部会话 + 其他活动输出设备（例如蓝牙免提通信端上的微信语音通话）正在发声的应用会话
                for (dev_id, dev_title, dev_sub, dev) in &all_devices {
                    let is_primary = *dev_id == primary_id;
                    let Ok(mgr) = dev.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) else {
                        continue;
                    };
                    let Ok(list) = mgr.GetSessionEnumerator() else {
                        continue;
                    };
                    for idx in 0..list.GetCount().unwrap_or(0) {
                        let Ok(ctrl) = list.GetSession(idx) else {
                            continue;
                        };
                        let state = ctrl.GetState().unwrap_or(AudioSessionStateExpired);
                        if state == AudioSessionStateExpired {
                            continue;
                        }
                        let active = state == AudioSessionStateActive;
                        let Ok(ctrl2) = ctrl.cast::<IAudioSessionControl2>() else {
                            continue;
                        };
                        let pid = ctrl2.GetProcessId().unwrap_or(0);
                        // 关键：IsSystemSoundsSession() 返回 S_OK 才是系统声音；返回 S_FALSE(1) 表示普通应用！
                        let is_sys = ctrl2.IsSystemSoundsSession() == S_OK || pid == 0;
                        // 非主设备上仅聚合正在活跃发声的非系统应用（例如微信通话走免提通信通道）
                        if !is_primary && (!active || is_sys) {
                            continue;
                        }
                        let exe_path = if is_sys {
                            None
                        } else {
                            query_process_path(pid)
                        };
                        let session_disp = ctrl
                            .GetDisplayName()
                            .ok()
                            .and_then(owned_pwstr)
                            .unwrap_or_default();
                        let app_key = if is_sys {
                            SYSTEM_SOUNDS_KEY.to_string()
                        } else {
                            exe_path
                                .as_ref()
                                .map(|p| p.to_string_lossy().to_ascii_lowercase())
                                .unwrap_or_else(|| format!("pid:{pid}"))
                        };
                        let display_name = if is_sys {
                            "系统声音".to_string()
                        } else {
                            friendly_app_name(exe_path.as_ref(), &session_disp)
                        };
                        let (vol, muted) = ctrl
                            .cast::<ISimpleAudioVolume>()
                            .ok()
                            .map(|sv| {
                                (
                                    sv.GetMasterVolume().unwrap_or(1.0).clamp(0.0, 1.0),
                                    sv.GetMute().map(|b| b.as_bool()).unwrap_or(false),
                                )
                            })
                            .unwrap_or((1.0, false));
                        let peak = if muted {
                            0.0
                        } else {
                            ctrl.cast::<IAudioMeterInformation>()
                                .ok()
                                .and_then(|m| m.GetPeakValue().ok())
                                .unwrap_or(0.0)
                                .clamp(0.0, 1.0)
                        };

                        let icon = if let Some(path) = exe_path.as_ref() {
                            if icon_cache.len() >= ICON_CACHE_MAX
                                && !icon_cache.contains_key(&app_key)
                            {
                                icon_cache.clear();
                            }
                            icon_cache
                                .entry(app_key.clone())
                                .or_insert_with(|| extract_exe_icon(path))
                                .clone()
                        } else {
                            None
                        };

                        let device_tag = (!is_primary).then(|| {
                            if dev_title == primary_title {
                                short_device_adapter_tag(dev_sub)
                                    .unwrap_or_else(|| dev_title.clone())
                            } else {
                                dev_title.clone()
                            }
                        });
                        let group_key = (dev_id.clone(), app_key.clone());
                        grouped
                            .entry(group_key)
                            .and_modify(|e| {
                                // 优先采纳正在发声会话的真实音量与静音态，避免被同应用静默空闲标签页的 100% 覆盖
                                if active && !e.active {
                                    e.volume = vol;
                                    e.muted = muted;
                                } else if active == e.active {
                                    e.volume = e.volume.max(vol);
                                    e.muted = e.muted && muted;
                                }
                                e.peak = e.peak.max(peak);
                                e.active |= active;
                                e.session_count += 1;
                                if e.icon.is_none() && icon.is_some() {
                                    e.icon = icon.clone();
                                }
                            })
                            .or_insert(AudioAppSession {
                                device_id: dev_id.clone(),
                                device_tag,
                                app_key,
                                display_name,
                                exe_path,
                                is_system: is_sys,
                                volume: vol,
                                muted,
                                peak,
                                session_count: 1,
                                active,
                                icon,
                            });
                    }
                }

                let mut apps: Vec<AudioAppSession> = grouped.into_values().collect();
                // 正在发声的应用排最前（按音量活跃与峰值靠前），静默应用居中，系统声音置底
                apps.sort_by(|a, b| {
                    let a_live = a.active || a.peak > 0.005;
                    let b_live = b.active || b.peak > 0.005;
                    a.is_system
                        .cmp(&b.is_system)
                        .then_with(|| b_live.cmp(&a_live))
                        .then_with(|| {
                            a.display_name
                                .to_ascii_lowercase()
                                .cmp(&b.display_name.to_ascii_lowercase())
                        })
                });
                snap.apps = apps;
            }
        }
        snap
    }

    fn handle_command(
        cmd: AudioMixerCommand,
        enumerator: &IMMDeviceEnumerator,
        cfg: &mut VolumeMixerConfig,
        selected_device_id: &mut Option<String>,
        prev_master: &mut HashMap<String, (f32, bool)>,
    ) -> bool {
        match cmd {
            AudioMixerCommand::SetMasterVolume {
                device_id,
                scalar,
                source,
            } => {
                let cap = cfg.ceiling_for(&device_id);
                let target = clamp_to_ceiling(scalar, cap);
                if let Some(dev) = find_device(enumerator, &device_id) {
                    if let Ok(ep) = unsafe { dev.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) }
                    {
                        unsafe {
                            let _ = ep.SetMasterVolumeLevelScalar(target, std::ptr::null());
                            if cfg.unmute.allows(source)
                                && ep.GetMute().map(|b| b.as_bool()).unwrap_or(false)
                            {
                                let _ = ep.SetMute(false, std::ptr::null());
                            }
                            let m = ep.GetMute().map(|b| b.as_bool()).unwrap_or(false);
                            prev_master.insert(device_id, (target, m));
                        }
                        return true;
                    }
                }
            }
            AudioMixerCommand::StepMasterVolume {
                device_id,
                direction,
                source,
            } => {
                let cap = cfg.ceiling_for(&device_id);
                if let Some(dev) = find_device(enumerator, &device_id) {
                    if let Ok(ep) = unsafe { dev.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) }
                    {
                        unsafe {
                            let cur = ep.GetMasterVolumeLevelScalar().unwrap_or(0.0);
                            let next = step_scalar_volume(cur, direction, cfg, cap);
                            let _ = ep.SetMasterVolumeLevelScalar(next, std::ptr::null());
                            if cfg.unmute.allows(source)
                                && ep.GetMute().map(|b| b.as_bool()).unwrap_or(false)
                            {
                                let _ = ep.SetMute(false, std::ptr::null());
                            }
                            let m = ep.GetMute().map(|b| b.as_bool()).unwrap_or(false);
                            prev_master.insert(device_id, (next, m));
                        }
                        return true;
                    }
                }
            }
            AudioMixerCommand::ToggleMasterMute { device_id } => {
                if let Some(dev) = find_device(enumerator, &device_id) {
                    if let Ok(ep) = unsafe { dev.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) }
                    {
                        unsafe {
                            let cur = ep.GetMute().map(|b| b.as_bool()).unwrap_or(false);
                            let _ = ep.SetMute(!cur, std::ptr::null());
                            let v = ep.GetMasterVolumeLevelScalar().unwrap_or(0.0);
                            prev_master.insert(device_id, (v, !cur));
                        }
                        return true;
                    }
                }
            }
            AudioMixerCommand::SelectViewDevice { device_id } => {
                *selected_device_id = (!device_id.is_empty()).then_some(device_id);
                return true;
            }
            AudioMixerCommand::SetDefaultDevice { device_id } => {
                if let Some(policy) = PolicyConfig::new() {
                    policy.set_default_all_roles(&device_id);
                }
                *selected_device_id = Some(device_id);
                return true;
            }
            AudioMixerCommand::SetAppVolume {
                device_id,
                app_key,
                scalar,
                source,
            } => {
                let target = scalar.clamp(0.0, 1.0);
                if let Some(dev) = find_device(enumerator, &device_id) {
                    let vols = collect_app_volumes(&dev, &app_key);
                    for (_, sv) in vols {
                        unsafe {
                            let _ = sv.SetMasterVolume(target, std::ptr::null());
                            if cfg.unmute.allows(source)
                                && sv.GetMute().map(|b| b.as_bool()).unwrap_or(false)
                            {
                                let _ = sv.SetMute(false, std::ptr::null());
                            }
                        }
                    }
                    return true;
                }
            }
            AudioMixerCommand::StepAppVolume {
                device_id,
                app_key,
                direction,
                source,
            } => {
                if let Some(dev) = find_device(enumerator, &device_id) {
                    let vols = collect_app_volumes(&dev, &app_key);
                    // 以正在发声会话为基准计算统一目标音量，保持同应用多子会话严格同步不漂移
                    let base_cur = vols
                        .iter()
                        .find(|(active, _)| *active)
                        .or_else(|| vols.first())
                        .map(|(_, sv)| unsafe { sv.GetMasterVolume().unwrap_or(1.0) })
                        .unwrap_or(1.0);
                    let next = step_scalar_volume(base_cur, direction, cfg, None);
                    for (_, sv) in vols {
                        unsafe {
                            let _ = sv.SetMasterVolume(next, std::ptr::null());
                            if cfg.unmute.allows(source)
                                && sv.GetMute().map(|b| b.as_bool()).unwrap_or(false)
                            {
                                let _ = sv.SetMute(false, std::ptr::null());
                            }
                        }
                    }
                    return true;
                }
            }
            AudioMixerCommand::ToggleAppMute { device_id, app_key } => {
                if let Some(dev) = find_device(enumerator, &device_id) {
                    let vols = collect_app_volumes(&dev, &app_key);
                    let any_unmuted = vols
                        .iter()
                        .any(|(_, sv)| unsafe { !sv.GetMute().map(|b| b.as_bool()).unwrap_or(false) });
                    for (_, sv) in vols {
                        unsafe {
                            let _ = sv.SetMute(any_unmuted, std::ptr::null());
                        }
                    }
                    return true;
                }
            }
            AudioMixerCommand::UpdateConfig(mut next) => {
                next.sanitize();
                *cfg = next;
                enforce_all_ceilings(enumerator, cfg, prev_master);
                return true;
            }
            AudioMixerCommand::SetUiVisible(_) | AudioMixerCommand::RefreshNow => {
                return true;
            }
        }
        false
    }

    #[cfg(test)]
    pub(super) fn probe_once_for_test() -> AudioMixerSnapshot {
        let Some(_com) = ComScope::enter() else {
            return AudioMixerSnapshot::default();
        };
        let Ok(enumerator) = (unsafe {
            CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL)
        }) else {
            return AudioMixerSnapshot::default();
        };
        let cfg = VolumeMixerConfig::default();
        let mut icon_cache = HashMap::new();
        poll_snapshot(&enumerator, &None, &cfg, &mut icon_cache)
    }

    pub fn worker_loop(
        mut cfg: VolumeMixerConfig,
        rx: mpsc::Receiver<AudioMixerCommand>,
        shared: Arc<Mutex<Arc<AudioMixerSnapshot>>>,
        stop: Arc<AtomicBool>,
        enabled: Arc<AtomicBool>,
        ui_visible: Arc<AtomicBool>,
        on_update: impl Fn() + Send + Sync + 'static,
    ) {
        cfg.sanitize();
        let Some(_com) = ComScope::enter() else {
            return;
        };
        let Ok(enumerator) = (unsafe {
            CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL)
        }) else {
            return;
        };

        let mut selected_device_id: Option<String> = None;
        let mut icon_cache: HashMap<String, Option<Arc<AppIconRgba>>> = HashMap::new();
        let mut prev_master: HashMap<String, (f32, bool)> = HashMap::new();

        // 启动时仅在插件已启用时读取快照并执行上限保护
        if enabled.load(Ordering::Relaxed) {
            let initial = poll_snapshot(&enumerator, &selected_device_id, &cfg, &mut icon_cache);
            for d in &initial.devices {
                prev_master.insert(d.id.clone(), (d.volume, d.muted));
            }
            if let Ok(mut g) = shared.lock() {
                *g = Arc::new(initial);
            }
        }

        while !stop.load(Ordering::Relaxed) {
            let is_enabled = enabled.load(Ordering::Relaxed);
            let visible = is_enabled && ui_visible.load(Ordering::Relaxed);
            let wait_timeout = if !is_enabled {
                Duration::from_secs(60)
            } else if visible {
                Duration::from_millis(85)
            } else if cfg.has_any_active_ceiling() {
                Duration::from_millis(320)
            } else {
                Duration::from_secs(5)
            };

            let mut need_poll = visible;
            match rx.recv_timeout(wait_timeout) {
                Ok(cmd) => {
                    if stop.load(Ordering::Relaxed) {
                        break;
                    }
                    if enabled.load(Ordering::Relaxed) {
                        if handle_command(
                            cmd,
                            &enumerator,
                            &mut cfg,
                            &mut selected_device_id,
                            &mut prev_master,
                        ) {
                            need_poll = true;
                        }
                    } else if let AudioMixerCommand::UpdateConfig(mut next) = cmd {
                        next.sanitize();
                        cfg = next;
                    }
                    while let Ok(more) = rx.try_recv() {
                        if stop.load(Ordering::Relaxed) {
                            break;
                        }
                        if enabled.load(Ordering::Relaxed) {
                            if handle_command(
                                more,
                                &enumerator,
                                &mut cfg,
                                &mut selected_device_id,
                                &mut prev_master,
                            ) {
                                need_poll = true;
                            }
                        } else if let AudioMixerCommand::UpdateConfig(mut next) = more {
                            next.sanitize();
                            cfg = next;
                        }
                    }
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }

            if stop.load(Ordering::Relaxed) {
                break;
            }
            if !enabled.load(Ordering::Relaxed) {
                continue;
            }

            if ui_visible.load(Ordering::Relaxed) || need_poll {
                let next = poll_snapshot(&enumerator, &selected_device_id, &cfg, &mut icon_cache);
                for d in &next.devices {
                    prev_master.insert(d.id.clone(), (d.volume, d.muted));
                }
                let changed = shared
                    .lock()
                    .map(|mut g| {
                        let diff = **g != next;
                        if diff {
                            *g = Arc::new(next);
                        }
                        diff
                    })
                    .unwrap_or(false);
                if changed {
                    on_update();
                }
            } else {
                enforce_all_ceilings(&enumerator, &cfg, &mut prev_master);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn volume_algorithms_percentage_logarithmic_and_fixed_db_behave_accurately() {
        // 1. 百分比算法（线性步进）
        let mut cfg = VolumeMixerConfig {
            algorithm: VolumeStepAlgorithm::Percentage,
            step_percent: 5,
            ..Default::default()
        };
        assert!((step_scalar_volume(0.45, 1, &cfg, None) - 0.50).abs() < 1e-4);
        assert!((step_scalar_volume(0.45, -1, &cfg, None) - 0.40).abs() < 1e-4);
        assert_eq!(step_scalar_volume(0.02, -1, &cfg, None), 0.0);

        // 2. 跟随对数刻度（-40..0 dB 感知曲线，来回互逆且低音量区更细腻）
        cfg.algorithm = VolumeStepAlgorithm::Logarithmic;
        cfg.log_step_db = 2.0;
        let mid_scalar = from_log_display(0.5); // -20 dB -> 0.10
        assert!((mid_scalar - 0.10).abs() < 1e-3);
        assert!((to_log_display(mid_scalar) - 0.5).abs() < 1e-3);
        let up = step_scalar_volume(mid_scalar, 1, &cfg, None); // -18 dB -> ~0.1259
        assert!((amplitude_to_db(up) - (-18.0)).abs() < 0.05);
        let down = step_scalar_volume(up, -1, &cfg, None);
        assert!((down - mid_scalar).abs() < 1e-3);

        // 3. 固定 dB 算法（直接按 ±fixed_db_step 缩放幅度，-6 dB 约为一半幅度）
        cfg.algorithm = VolumeStepAlgorithm::FixedDb;
        cfg.fixed_db_step = 6.0;
        let half = step_scalar_volume(1.0, -1, &cfg, None);
        assert!((half - 0.5012).abs() < 0.01);
        let back = step_scalar_volume(half, 1, &cfg, None);
        assert!((back - 1.0).abs() < 0.01);
        // 静音 0.0 向上一步从 -40 dB 起跳
        let from_zero = step_scalar_volume(0.0, 1, &cfg, None);
        assert!(from_zero > 0.01 && from_zero < 0.05);
    }

    #[test]
    fn volume_ceiling_clamps_both_specific_and_global_devices() {
        let mut cfg = VolumeMixerConfig::default();
        cfg.upsert_ceiling(String::new(), "全部播放设备".into(), 85, true);
        cfg.upsert_ceiling("dev-headset".into(), "耳机".into(), 60, true);

        // 独立设备天花板优先于全局天花板
        assert_eq!(cfg.ceiling_percent_for("dev-headset"), Some(60));
        assert_eq!(cfg.ceiling_percent_for("dev-speaker"), Some(85));

        let cap = cfg.ceiling_for("dev-headset");
        assert!((slider_to_scalar(1.0, VolumeStepAlgorithm::Percentage, cap) - 0.60).abs() < 1e-4);
        assert!((step_scalar_volume(0.58, 1, &cfg, cap) - 0.60).abs() < 1e-4);
        assert!((step_scalar_volume(0.75, 1, &cfg, cap) - 0.60).abs() < 1e-4);

        // 禁用规则后不再限制
        cfg.upsert_ceiling("dev-headset".into(), "耳机".into(), 60, false);
        assert_eq!(cfg.ceiling_percent_for("dev-headset"), Some(85));
    }

    #[test]
    fn unmute_on_adjust_switches_work_independently_per_action() {
        let mut u = UnmuteOnAdjustConfig::default();
        assert!(u.allows(VolumeAdjustSource::VolumeKeys));
        assert!(u.allows(VolumeAdjustSource::AppVolume));
        assert!(u.allows(VolumeAdjustSource::Wheel));
        assert!(u.allows(VolumeAdjustSource::PanelSlider));

        u.wheel = false;
        u.app_volume = false;
        assert!(u.allows(VolumeAdjustSource::VolumeKeys));
        assert!(!u.allows(VolumeAdjustSource::AppVolume));
        assert!(!u.allows(VolumeAdjustSource::Wheel));
        assert!(u.allows(VolumeAdjustSource::PanelSlider));
    }

    #[test]
    fn split_device_friendly_name_extracts_title_and_adapter() {
        assert_eq!(
            split_device_friendly_name("扬声器 (Realtek USB Audio)"),
            ("扬声器".to_string(), "(Realtek USB Audio)".to_string())
        );
        assert_eq!(
            split_device_friendly_name("AirPods Pro"),
            ("AirPods Pro".to_string(), String::new())
        );
        assert_eq!(
            short_device_adapter_tag("(2- Realtek(R) Audio)"),
            Some("Realtek".to_string())
        );
        assert_eq!(
            short_device_adapter_tag("(ToDesk Virtual Audio)"),
            Some("ToDesk".to_string())
        );
        assert_eq!(
            short_device_adapter_tag("(Hands-Free AG Audio)"),
            Some("免提".to_string())
        );
    }

    #[cfg(windows)]
    #[test]
    fn windows_friendly_app_names_and_wasapi_session_isolation_work() {
        use windows::Win32::Foundation::{S_FALSE, S_OK};

        // 回归验证：IsSystemSoundsSession() 返回 S_FALSE 表示普通应用，而 S_FALSE.is_ok() 为 true，
        // 因此必须严格比较 == S_OK，绝不能用 .is_ok()！
        assert_ne!(S_OK, S_FALSE);
        assert!(S_FALSE.is_ok());

        assert_eq!(
            platform::friendly_app_name(
                Some(&PathBuf::from(r"C:\Program Files\Tencent\WeChat\WeChat.exe")),
                ""
            ),
            "微信"
        );
        assert_eq!(
            platform::friendly_app_name(
                Some(&PathBuf::from(r"C:\Program Files\Tencent\Weixin\Weixin.exe")),
                ""
            ),
            "微信"
        );
        assert_eq!(
            platform::friendly_app_name(
                Some(&PathBuf::from(r"C:\Program Files\QQMusic\QQMusic.exe")),
                ""
            ),
            "QQ音乐"
        );
        assert_eq!(
            platform::friendly_app_name(
                Some(&PathBuf::from(r"C:\Program Files\Google\Chrome\chrome.exe")),
                ""
            ),
            "Chrome"
        );
        assert_eq!(
            platform::friendly_app_name(
                Some(&PathBuf::from(r"C:\Program Files (x86)\Microsoft\Edge\msedge.exe")),
                ""
            ),
            "Edge"
        );

        // 在本机真实 WASAPI 环境下枚举一次，确认不会崩溃且任何带可执行路径的应用都不会被误归类为系统声音
        let snap = platform::probe_once_for_test();
        for app in &snap.apps {
            if app.exe_path.is_some() {
                assert!(
                    !app.is_system && app.app_key != platform::SYSTEM_SOUNDS_KEY,
                    "带进程路径的应用 {:?} 不应被误归类为系统声音",
                    app.display_name
                );
            }
            assert!(
                !app.device_id.is_empty(),
                "应用 {:?} 应绑定到具体音频设备 ID",
                app.display_name
            );
        }
        eprintln!(
            "[WASAPI 实测] 设备数={}，会话数={}，设备={:?}，应用={:?}",
            snap.devices.len(),
            snap.apps.len(),
            snap.devices
                .iter()
                .map(|d| format!("{}{}(默认={})", d.title, d.subtitle, d.is_default))
                .collect::<Vec<_>>(),
            snap.apps
                .iter()
                .map(|a| format!(
                    "{}(sys={}, active={}, vol={}%, dev_tag={:?})",
                    a.display_name,
                    a.is_system,
                    a.active,
                    (a.volume * 100.0).round() as u32,
                    a.device_tag
                ))
                .collect::<Vec<_>>()
        );
    }
}
