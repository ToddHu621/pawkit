//! 灵动岛独立提示音配置模型（与 Windows 系统通知完全解耦，默认关闭）。

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

fn default_true() -> bool {
    true
}

fn default_volume_pct() -> u8 {
    70
}

/// 内置纯 Rust 合成的 8 款经典轻提示音效（零外部音频版权风险、零磁盘占用）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum BuiltinSoundPreset {
    /// 柔和风铃：温暖大三度五声双音（C6 → E6）
    #[default]
    GentleChime,
    /// 经典三音：标志性上扬三连音（G5 → C6 → E6）
    TriTone,
    /// 清脆水滴：频率上扬水泡滑音
    WaterDrop,
    /// 水晶轻敲：高纯度玻璃泛音轻击
    GlassPing,
    /// 暖木马林巴：温润双音木琴跃动（E5 → A5）
    WarmMarimba,
    /// 经典叮咚：沉稳门铃/广播大三度下行双音（E5 → C5）
    DingDong,
    /// 清脆铜铃：传统小铃铛清亮余韵（适合待办/验证码）
    SoftBell,
    /// 八音盒：清甜四音琶音点缀（C6 → E6 → G6 → C7）
    MusicBox,
}

impl BuiltinSoundPreset {
    pub const ALL: [Self; 8] = [
        Self::GentleChime,
        Self::TriTone,
        Self::WaterDrop,
        Self::GlassPing,
        Self::WarmMarimba,
        Self::DingDong,
        Self::SoftBell,
        Self::MusicBox,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::GentleChime => "柔和风铃",
            Self::TriTone => "经典三音",
            Self::WaterDrop => "清脆水滴",
            Self::GlassPing => "水晶轻敲",
            Self::WarmMarimba => "暖木马林巴",
            Self::DingDong => "经典叮咚",
            Self::SoftBell => "清脆铜铃",
            Self::MusicBox => "八音盒",
        }
    }
}

/// 提示音来源：内置合成 / 本地音效目录（`%APPDATA%\Pawkit\sounds\`）/ 自定义 `.wav` 路径。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum IslandSoundSource {
    #[default]
    Builtin,
    LocalDir,
    CustomPath,
}

impl IslandSoundSource {
    pub const ALL: [Self; 3] = [Self::Builtin, Self::LocalDir, Self::CustomPath];

    pub fn label(self) -> &'static str {
        match self {
            Self::Builtin => "内置音效",
            Self::LocalDir => "本地目录",
            Self::CustomPath => "自定义 WAV",
        }
    }
}

/// 可独立控制是否播放提示音的提醒类别。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum IslandSoundCategory {
    /// 健康提醒（喝水 / 久坐 / 专注）
    Health,
    /// 待办到点
    Todo,
    /// 邮件与验证码
    MailOtp,
    /// 日程提醒
    Calendar,
    /// 系统状态（电量、网络、蓝牙连接；不含按键级噪声）
    SystemStatus,
    /// 聊天消息（微信/企微/飞书/钉钉/QQ）
    Messenger,
    /// 其他提醒（下班、天气预警、护理、AI 任务与外部通知）
    Other,
}

impl IslandSoundCategory {
    pub const ALL: [Self; 7] = [
        Self::Health,
        Self::Todo,
        Self::MailOtp,
        Self::Calendar,
        Self::SystemStatus,
        Self::Messenger,
        Self::Other,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Health => "健康提醒",
            Self::Todo => "待办到点",
            Self::MailOtp => "邮件与验证码",
            Self::Calendar => "日程提醒",
            Self::SystemStatus => "系统状态",
            Self::Messenger => "聊天消息",
            Self::Other => "其他提醒",
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            Self::Health => "喝水 / 久坐 / 专注",
            Self::Todo => "待办定时提醒与追催",
            Self::MailOtp => "新邮箱验证码到达",
            Self::Calendar => "会议与日程提前提醒",
            Self::SystemStatus => "电量、网络、蓝牙连接",
            Self::Messenger => "微信 / 企微 / 飞书 / 钉钉 / QQ",
            Self::Other => "下班、天气预警、护理与 AI 任务",
        }
    }
}

/// 按类别勾选是否播放提示音（默认预勾选 4 类核心提醒，系统状态/聊天/其他按需开启）。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct IslandSoundCategories {
    #[serde(default = "default_true")]
    pub health: bool,
    #[serde(default = "default_true")]
    pub todo: bool,
    #[serde(default = "default_true")]
    pub mail_otp: bool,
    #[serde(default = "default_true")]
    pub calendar: bool,
    #[serde(default)]
    pub system_status: bool,
    #[serde(default)]
    pub messenger: bool,
    #[serde(default)]
    pub other: bool,
}

impl Default for IslandSoundCategories {
    fn default() -> Self {
        Self {
            health: true,
            todo: true,
            mail_otp: true,
            calendar: true,
            system_status: false,
            messenger: false,
            other: false,
        }
    }
}

impl IslandSoundCategories {
    pub fn is_enabled(&self, cat: IslandSoundCategory) -> bool {
        match cat {
            IslandSoundCategory::Health => self.health,
            IslandSoundCategory::Todo => self.todo,
            IslandSoundCategory::MailOtp => self.mail_otp,
            IslandSoundCategory::Calendar => self.calendar,
            IslandSoundCategory::SystemStatus => self.system_status,
            IslandSoundCategory::Messenger => self.messenger,
            IslandSoundCategory::Other => self.other,
        }
    }

    pub fn get_mut(&mut self, cat: IslandSoundCategory) -> &mut bool {
        match cat {
            IslandSoundCategory::Health => &mut self.health,
            IslandSoundCategory::Todo => &mut self.todo,
            IslandSoundCategory::MailOtp => &mut self.mail_otp,
            IslandSoundCategory::Calendar => &mut self.calendar,
            IslandSoundCategory::SystemStatus => &mut self.system_status,
            IslandSoundCategory::Messenger => &mut self.messenger,
            IslandSoundCategory::Other => &mut self.other,
        }
    }

    pub fn enabled_count(&self) -> usize {
        IslandSoundCategory::ALL
            .into_iter()
            .filter(|&c| self.is_enabled(c))
            .count()
    }
}

/// 「在岛上播放提示音」配置（默认关闭，完全独立于 Windows 系统通知）。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct IslandSoundConfig {
    /// 独立总开关（默认关闭）。
    #[serde(default)]
    pub enabled: bool,
    /// 音效来源（内置 / 本地目录 / 自定义路径）。
    #[serde(default)]
    pub source: IslandSoundSource,
    /// 内置经典音效选择（同时作为本地/自定义文件失效时的自动回退音效）。
    #[serde(default)]
    pub builtin_preset: BuiltinSoundPreset,
    /// 本地目录（`%APPDATA%\Pawkit\sounds\`）下选中的 `.wav` 文件名。
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub local_file: String,
    /// 自定义 `.wav` 文件完整路径。
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub custom_wav_path: String,
    /// 软件播放音量百分比（10..=100，默认 70，不修改系统全局音量）。
    #[serde(default = "default_volume_pct")]
    pub volume_pct: u8,
    /// 各类提醒是否响铃。
    #[serde(default)]
    pub categories: IslandSoundCategories,
    /// 预留：按类别覆写内置音效（一期默认空，向后兼容扩展）。
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub category_overrides: BTreeMap<IslandSoundCategory, BuiltinSoundPreset>,
}

impl Default for IslandSoundConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            source: IslandSoundSource::Builtin,
            builtin_preset: BuiltinSoundPreset::GentleChime,
            local_file: String::new(),
            custom_wav_path: String::new(),
            volume_pct: default_volume_pct(),
            categories: IslandSoundCategories::default(),
            category_overrides: BTreeMap::new(),
        }
    }
}

impl IslandSoundConfig {
    pub fn sanitize(&mut self) {
        self.volume_pct = self.volume_pct.clamp(10, 100);
        self.local_file = self.local_file.trim().to_owned();
        self.custom_wav_path = self.custom_wav_path.trim().to_owned();
    }

    pub fn active_sound_label(&self) -> String {
        match self.source {
            IslandSoundSource::Builtin => self.builtin_preset.label().to_owned(),
            IslandSoundSource::LocalDir => {
                if self.local_file.is_empty() {
                    format!("{}（未选本地文件）", self.builtin_preset.label())
                } else {
                    self.local_file
                        .strip_suffix(".wav")
                        .or_else(|| self.local_file.strip_suffix(".WAV"))
                        .unwrap_or(&self.local_file)
                        .to_owned()
                }
            }
            IslandSoundSource::CustomPath => {
                if self.custom_wav_path.is_empty() {
                    format!("{}（未选路径）", self.builtin_preset.label())
                } else {
                    std::path::Path::new(&self.custom_wav_path)
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("自定义 WAV")
                        .to_owned()
                }
            }
        }
    }
}
