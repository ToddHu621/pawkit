//! 灵动岛独立提示音引擎：
//! - 完全独立于 Windows 系统通知（绝不调用 ToastNotifier / Shell_NotifyIcon / MessageBeep）；
//! - 8 款纯 Rust 数学合成经典轻音效（零外部音频版权风险、零磁盘依赖）；
//! - 纯 Rust RIFF/WAVE 解码器（8/16/24/32-bit PCM & 32-bit Float、4MB/8 秒保护与软音量缩放）；
//! - 基于 WinMM `waveOut` 的按需独立音频线程（零闲置句柄占用、试听即时打断、不与木鱼互斥）；
//! - 统一免打扰协调器：严格遵守总开关（默认关闭）、提醒表面可见性、锁屏/息屏、全屏隐藏、去重与节流。

use crate::care::notify_queue::NotifyCategory;
use crate::config::{
    BuiltinSoundPreset, IslandSoundCategory, IslandSoundConfig, IslandSoundSource,
};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

pub const SYNTH_SAMPLE_RATE: u32 = 44_100;
pub const MAX_CUSTOM_WAV_BYTES: u64 = 4 * 1024 * 1024;
pub const MAX_PLAYBACK_SECS: f64 = 8.0;
pub const STARTUP_SOUND_GRACE: Duration = Duration::from_secs(2);
pub const NORMAL_SOUND_MIN_GAP: Duration = Duration::from_millis(800);
pub const SYSTEM_SOUND_MIN_GAP: Duration = Duration::from_millis(1500);
const MAX_LOCAL_SOUND_FILES: usize = 128;

/// 解码或合成后的标准 16-bit PCM 音频缓冲。
#[derive(Clone, Debug)]
pub struct PcmAudio {
    pub sample_rate: u32,
    pub channels: u16,
    pub samples: Vec<i16>,
}

/// 提示音实际解析结果（包含是否发生了失效回退）。
#[derive(Clone, Debug)]
pub struct ResolvedSound {
    pub audio: PcmAudio,
    pub fallback_reason: Option<String>,
}

/// 自定义/本地 WAV 的静态体检结果（供设置页展示温和状态提示）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SoundPathCheck {
    Ok,
    Empty,
    NotFound,
    InvalidPath(&'static str),
    TooLarge,
    UnsupportedFormat(String),
}

impl SoundPathCheck {
    pub fn is_ok(&self) -> bool {
        matches!(self, Self::Ok)
    }

    pub fn summary(&self) -> Option<String> {
        match self {
            Self::Ok => None,
            Self::Empty => Some("尚未选择音频文件，将自动使用所选内置音效".into()),
            Self::NotFound => Some("文件不存在或已移动，将自动回退内置音效".into()),
            Self::InvalidPath(msg) => Some(format!("{msg}，将自动回退内置音效")),
            Self::TooLarge => Some("文件超过 4 MB 上限，将自动回退内置音效".into()),
            Self::UnsupportedFormat(err) => Some(format!("{err}，将自动回退内置音效")),
        }
    }
}

/// 将底层 `NotifyCategory` 映射到面向用户的声音类别（按键噪声与操作回执永久静音）。
pub fn sound_category_for_notify(category: NotifyCategory) -> Option<IslandSoundCategory> {
    match category {
        NotifyCategory::Hydration | NotifyCategory::Sedentary | NotifyCategory::Focus => {
            Some(IslandSoundCategory::Health)
        }
        NotifyCategory::Todo => Some(IslandSoundCategory::Todo),
        NotifyCategory::MailOtp => Some(IslandSoundCategory::MailOtp),
        NotifyCategory::CalendarMeeting => Some(IslandSoundCategory::Calendar),
        NotifyCategory::Battery
        | NotifyCategory::Power
        | NotifyCategory::Network
        | NotifyCategory::Bluetooth => Some(IslandSoundCategory::SystemStatus),
        NotifyCategory::Messenger => Some(IslandSoundCategory::Messenger),
        NotifyCategory::OffWork
        | NotifyCategory::Weather
        | NotifyCategory::Care
        | NotifyCategory::AiSession
        | NotifyCategory::Plugin => Some(IslandSoundCategory::Other),
        // 按键级高频提示、Windows 自带插拔音以及交互操作回执：永久静音
        NotifyCategory::CapsLock
        | NotifyCategory::NumLock
        | NotifyCategory::ImeSwitch
        | NotifyCategory::SystemVolume
        | NotifyCategory::PrivacyMic
        | NotifyCategory::PrivacyCam
        | NotifyCategory::AudioDevice
        | NotifyCategory::UsbDevice
        | NotifyCategory::DisplayChange
        | NotifyCategory::Greeting
        | NotifyCategory::FileShelf
        | NotifyCategory::ContextSuggestion
        | NotifyCategory::System => None,
    }
}

/// 扫描 `%APPDATA%\Pawkit\sounds\` 中的 `.wav` 文件名列表（按名称排序，最多 128 个）。
pub fn list_local_sound_files() -> Vec<String> {
    list_local_sound_files_in(&pawkit_core::sounds_dir())
}

pub fn list_local_sound_files_in(dir: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut files = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let is_wav = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("wav"));
        if !is_wav {
            continue;
        }
        if let Ok(meta) = entry.metadata() {
            if meta.len() == 0 || meta.len() > MAX_CUSTOM_WAV_BYTES {
                continue;
            }
        }
        if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
            if !name.trim().is_empty() {
                files.push(name.to_owned());
            }
        }
    }
    files.sort_by_key(|name| name.to_ascii_lowercase());
    files.truncate(MAX_LOCAL_SOUND_FILES);
    files
}

/// 校验本地目录文件名，禁止路径穿越（`..` / 分隔符）。
fn sanitize_local_filename(name: &str) -> Option<&str> {
    let trimmed = name.trim();
    if trimmed.is_empty()
        || trimmed.contains(['/', '\\', ':', '\0'])
        || trimmed == "."
        || trimmed == ".."
        || trimmed.contains("..")
    {
        return None;
    }
    Some(trimmed)
}

/// 校验自定义 WAV 路径（本地常规 `.wav` 文件，拒绝控制字符与 URL）。
pub fn validate_custom_wav_path(raw: &str) -> Result<PathBuf, SoundPathCheck> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(SoundPathCheck::Empty);
    }
    if trimmed.chars().any(|c| c.is_control()) || trimmed.contains("://") {
        return Err(SoundPathCheck::InvalidPath("路径格式无效"));
    }
    let path = PathBuf::from(trimmed);
    let is_wav = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("wav"));
    if !is_wav {
        return Err(SoundPathCheck::InvalidPath("仅支持 .wav 音频文件"));
    }
    let Ok(meta) = std::fs::metadata(&path) else {
        return Err(SoundPathCheck::NotFound);
    };
    if !meta.is_file() {
        return Err(SoundPathCheck::InvalidPath("目标不是音频文件"));
    }
    if meta.len() == 0 {
        return Err(SoundPathCheck::UnsupportedFormat("音频文件为空".into()));
    }
    if meta.len() > MAX_CUSTOM_WAV_BYTES {
        return Err(SoundPathCheck::TooLarge);
    }
    Ok(path)
}

/// 供设置页展示当前所选音频源的健康状态。
pub fn inspect_sound_config(cfg: &IslandSoundConfig) -> SoundPathCheck {
    inspect_sound_config_in(cfg, &pawkit_core::sounds_dir())
}

pub fn inspect_sound_config_in(cfg: &IslandSoundConfig, sounds_dir: &Path) -> SoundPathCheck {
    let path = match cfg.source {
        IslandSoundSource::Builtin => return SoundPathCheck::Ok,
        IslandSoundSource::LocalDir => {
            let Some(name) = sanitize_local_filename(&cfg.local_file) else {
                return SoundPathCheck::Empty;
            };
            sounds_dir.join(name)
        }
        IslandSoundSource::CustomPath => match validate_custom_wav_path(&cfg.custom_wav_path) {
            Ok(p) => p,
            Err(err) => return err,
        },
    };
    let Ok(meta) = std::fs::metadata(&path) else {
        return SoundPathCheck::NotFound;
    };
    if !meta.is_file() {
        return SoundPathCheck::InvalidPath("目标不是音频文件");
    }
    if meta.len() == 0 {
        return SoundPathCheck::UnsupportedFormat("音频文件为空".into());
    }
    if meta.len() > MAX_CUSTOM_WAV_BYTES {
        return SoundPathCheck::TooLarge;
    }
    match std::fs::read(&path).and_then(|bytes| {
        decode_wav_to_pcm16(&bytes, 100).map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))
    }) {
        Ok(_) => SoundPathCheck::Ok,
        Err(err) => SoundPathCheck::UnsupportedFormat(err.to_string()),
    }
}

/// 按配置解析实际可播放 PCM；当本地/自定义文件不可用时优雅回退到选定的内置音效。
pub fn resolve_sound_audio(
    cfg: &IslandSoundConfig,
    category: Option<IslandSoundCategory>,
) -> ResolvedSound {
    resolve_sound_audio_in(cfg, category, &pawkit_core::sounds_dir())
}

pub fn resolve_sound_audio_in(
    cfg: &IslandSoundConfig,
    category: Option<IslandSoundCategory>,
    sounds_dir: &Path,
) -> ResolvedSound {
    let preset = category
        .and_then(|c| cfg.category_overrides.get(&c).copied())
        .unwrap_or(cfg.builtin_preset);
    let vol = cfg.volume_pct.clamp(10, 100);

    let external_path: Option<Result<PathBuf, String>> = match cfg.source {
        IslandSoundSource::Builtin => None,
        IslandSoundSource::LocalDir => Some(
            sanitize_local_filename(&cfg.local_file)
                .map(|n| sounds_dir.join(n))
                .ok_or_else(|| "尚未选择本地音效文件".to_owned()),
        ),
        IslandSoundSource::CustomPath => Some(
            validate_custom_wav_path(&cfg.custom_wav_path)
                .map_err(|e| e.summary().unwrap_or_else(|| "自定义音频无效".into())),
        ),
    };

    if let Some(path_res) = external_path {
        match path_res.and_then(|p| load_wav_file(&p, vol)) {
            Ok(audio) => {
                return ResolvedSound {
                    audio,
                    fallback_reason: None,
                };
            }
            Err(reason) => {
                return ResolvedSound {
                    audio: scaled_builtin_audio(preset, vol),
                    fallback_reason: Some(reason),
                };
            }
        }
    }

    ResolvedSound {
        audio: scaled_builtin_audio(preset, vol),
        fallback_reason: None,
    }
}

fn load_wav_file(path: &Path, volume_pct: u8) -> Result<PcmAudio, String> {
    let meta = std::fs::metadata(path).map_err(|_| "音频文件不存在或无法访问".to_owned())?;
    if !meta.is_file() {
        return Err("目标路径不是文件".into());
    }
    if meta.len() == 0 {
        return Err("音频文件为空".into());
    }
    if meta.len() > MAX_CUSTOM_WAV_BYTES {
        return Err("音频文件超过 4 MB 上限".into());
    }
    let bytes = std::fs::read(path).map_err(|e| format!("读取音频失败：{e}"))?;
    decode_wav_to_pcm16(&bytes, volume_pct)
}

/// 将软件音量百分比（10..=100）映射为符合人耳听感对数特性的振幅增益。
#[inline]
pub fn volume_gain(volume_pct: u8) -> f32 {
    let norm = f32::from(volume_pct.clamp(10, 100)) / 100.0;
    // 温和幂曲线（norm^1.6），在 20%–60% 区间调节比线性更自然
    norm.powf(1.6)
}

/// 纯 Rust RIFF/WAVE 解码器：支持 8/16/24/32-bit PCM 与 32-bit IEEE Float，1–2 声道，
/// 自动跳过扩展元信息块，超长音频在 8 秒处平滑淡出截断，并应用软件音量缩放。
pub fn decode_wav_to_pcm16(bytes: &[u8], volume_pct: u8) -> Result<PcmAudio, String> {
    if bytes.len() < 44 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err("不是有效的 RIFF/WAVE 音频文件".into());
    }
    let mut offset = 12usize;
    let mut format_tag: Option<u16> = None;
    let mut channels: u16 = 0;
    let mut sample_rate: u32 = 0;
    let mut bits_per_sample: u16 = 0;
    let mut data_slice: Option<&[u8]> = None;

    while offset + 8 <= bytes.len() {
        let chunk_id = &bytes[offset..offset + 4];
        let chunk_size = u32::from_le_bytes([
            bytes[offset + 4],
            bytes[offset + 5],
            bytes[offset + 6],
            bytes[offset + 7],
        ]) as usize;
        let payload_start = offset + 8;
        let payload_end = payload_start.saturating_add(chunk_size).min(bytes.len());
        let payload = &bytes[payload_start..payload_end];

        if chunk_id == b"fmt " {
            if payload.len() < 16 {
                return Err("WAV fmt 头部不完整".into());
            }
            let mut tag = u16::from_le_bytes([payload[0], payload[1]]);
            channels = u16::from_le_bytes([payload[2], payload[3]]);
            sample_rate = u32::from_le_bytes([payload[4], payload[5], payload[6], payload[7]]);
            bits_per_sample = u16::from_le_bytes([payload[14], payload[15]]);
            // WAVE_FORMAT_EXTENSIBLE (0xFFFE): 子格式 GUID 前 2 字节携带真实 format_tag (1=PCM, 3=Float)
            if tag == 0xFFFE && payload.len() >= 40 {
                tag = u16::from_le_bytes([payload[24], payload[25]]);
            }
            format_tag = Some(tag);
        } else if chunk_id == b"data" {
            data_slice = Some(payload);
        }

        // RIFF chunk 按偶数字节对齐
        let padded = chunk_size.saturating_add(chunk_size & 1);
        offset = payload_start.saturating_add(padded);
        if offset <= payload_start && chunk_size > 0 {
            break;
        }
    }

    let tag = format_tag.ok_or_else(|| "WAV 缺少 fmt 格式块".to_owned())?;
    let data = data_slice.ok_or_else(|| "WAV 缺少音频数据块".to_owned())?;
    if !(1..=2).contains(&channels) {
        return Err(format!("暂不支持 {channels} 声道 WAV（仅支持单声道或立体声）"));
    }
    if !(8_000..=192_000).contains(&sample_rate) {
        return Err(format!("不支持的 WAV 采样率：{sample_rate} Hz"));
    }

    let bytes_per_sample = match (tag, bits_per_sample) {
        (1, 8) => 1usize,
        (1, 16) => 2,
        (1, 24) => 3,
        (1, 32) => 4,
        (3, 32) => 4,
        _ => {
            return Err(format!(
                "不支持的 WAV 编码（格式 {tag} / {bits_per_sample}-bit），请使用标准 PCM/Float WAV"
            ));
        }
    };

    let frame_bytes = bytes_per_sample * usize::from(channels);
    if frame_bytes == 0 || data.len() < frame_bytes {
        return Err("WAV 音频数据为空".into());
    }

    let total_frames = data.len() / frame_bytes;
    let max_frames = (f64::from(sample_rate) * MAX_PLAYBACK_SECS).round() as usize;
    let frames_to_read = total_frames.min(max_frames.max(1));
    let truncated = total_frames > max_frames;

    let gain = volume_gain(volume_pct);
    let mut samples = Vec::with_capacity(frames_to_read * usize::from(channels));
    for frame in 0..frames_to_read {
        let base = frame * frame_bytes;
        for ch in 0..usize::from(channels) {
            let p = base + ch * bytes_per_sample;
            let norm: f32 = match (tag, bits_per_sample) {
                (1, 8) => (f32::from(data[p]) - 128.0) / 128.0,
                (1, 16) => f32::from(i16::from_le_bytes([data[p], data[p + 1]])) / 32768.0,
                (1, 24) => {
                    let sign_ext = if data[p + 2] & 0x80 != 0 { 0xFF } else { 0x00 };
                    let v = i32::from_le_bytes([data[p], data[p + 1], data[p + 2], sign_ext]);
                    v as f32 / 8_388_608.0
                }
                (1, 32) => {
                    let v = i32::from_le_bytes([data[p], data[p + 1], data[p + 2], data[p + 3]]);
                    (v as f64 / 2_147_483_648.0) as f32
                }
                (3, 32) => {
                    let f = f32::from_le_bytes([data[p], data[p + 1], data[p + 2], data[p + 3]]);
                    if f.is_finite() {
                        f.clamp(-1.0, 1.0)
                    } else {
                        0.0
                    }
                }
                _ => 0.0,
            };
            let scaled = (norm * gain).clamp(-1.0, 1.0);
            let s16 = (scaled * f32::from(i16::MAX))
                .round()
                .clamp(f32::from(i16::MIN), f32::from(i16::MAX)) as i16;
            samples.push(s16);
        }
    }

    // 超长音频末尾 150ms 平滑淡出，避免硬切产生“咔哒”爆音
    if truncated {
        let fade_frames = ((f64::from(sample_rate) * 0.15).round() as usize).min(frames_to_read);
        let fade_start = frames_to_read.saturating_sub(fade_frames);
        let ch_count = usize::from(channels);
        for f in fade_start..frames_to_read {
            let t = (frames_to_read - 1 - f) as f32 / fade_frames.max(1) as f32;
            for ch in 0..ch_count {
                let idx = f * ch_count + ch;
                samples[idx] = (f32::from(samples[idx]) * t).round() as i16;
            }
        }
    }

    Ok(PcmAudio {
        sample_rate,
        channels,
        samples,
    })
}

// ==================== 8 款经典纯 Rust 合成内置提示音 ====================

fn synthesize_note(
    buf: &mut [f64],
    start_sec: f64,
    duration_sec: f64,
    base_hz: f64,
    harmonics: &[(f64, f64, f64)], // (频率倍数, 振幅, 衰减时间常数 tau)
    attack_sec: f64,
) {
    use std::f64::consts::{PI, TAU};
    let sr = f64::from(SYNTH_SAMPLE_RATE);
    let start_idx = (start_sec * sr).round() as usize;
    let count = (duration_sec * sr).round() as usize;
    let tail_sec = 0.014_f64.min(duration_sec * 0.3);

    for i in 0..count {
        let pos = start_idx + i;
        if pos >= buf.len() {
            break;
        }
        let t = i as f64 / sr;
        let attack = if t < attack_sec {
            0.5 - 0.5 * (PI * t / attack_sec).cos()
        } else {
            1.0
        };
        let release = if t > duration_sec - tail_sec {
            let u = ((t - (duration_sec - tail_sec)) / tail_sec).clamp(0.0, 1.0);
            0.5 + 0.5 * (PI * u).cos()
        } else {
            1.0
        };
        let mut sum = 0.0;
        for &(mult, amp, tau) in harmonics {
            sum += amp * (-t / tau).exp() * (TAU * base_hz * mult * t).sin();
        }
        buf[pos] += sum * attack * release;
    }
}

fn finalize_synth(buf: &[f64], target_peak: f64) -> Vec<i16> {
    let mut peak = 0.0_f64;
    for &v in buf {
        peak = peak.max(v.abs());
    }
    let scale = if peak > 1e-6 { target_peak / peak } else { 0.0 };
    buf.iter()
        .map(|&v| {
            let soft = (v * scale * 1.08).tanh() * 0.94;
            (soft * f64::from(i16::MAX))
                .round()
                .clamp(f64::from(i16::MIN), f64::from(i16::MAX)) as i16
        })
        .collect()
}

/// 合成指定内置经典音效（44.1kHz 单声道 16-bit PCM，满幅约 -2dB，供软音量再缩放）。
pub fn build_builtin_sound_pcm(preset: BuiltinSoundPreset) -> Vec<i16> {
    use std::f64::consts::{PI, TAU};
    let sr = f64::from(SYNTH_SAMPLE_RATE);

    match preset {
        BuiltinSoundPreset::GentleChime => {
            // 柔和风铃：温暖大三度双音（C6 → E6）
            let mut buf = vec![0.0_f64; (sr * 0.48) as usize];
            let h = [(1.0, 0.72, 0.145), (2.0, 0.22, 0.075), (3.0, 0.08, 0.042)];
            synthesize_note(&mut buf, 0.000, 0.34, 1046.50, &h, 0.005);
            synthesize_note(&mut buf, 0.115, 0.36, 1318.51, &h, 0.005);
            finalize_synth(&buf, 0.78)
        }
        BuiltinSoundPreset::TriTone => {
            // 经典三音：标志性上扬三连铃（G5 → C6 → E6）
            let mut buf = vec![0.0_f64; (sr * 0.50) as usize];
            let h = [
                (1.0, 0.74, 0.120),
                (2.0, 0.26, 0.062),
                (3.0, 0.10, 0.034),
            ];
            synthesize_note(&mut buf, 0.000, 0.24, 783.99, &h, 0.003);
            synthesize_note(&mut buf, 0.105, 0.25, 1046.50, &h, 0.003);
            synthesize_note(&mut buf, 0.210, 0.29, 1318.51, &h, 0.003);
            finalize_synth(&buf, 0.80)
        }
        BuiltinSoundPreset::WaterDrop => {
            // 清脆水滴：经典气泡上扬滑音 + 轻微二次水纹回弹
            let len = (sr * 0.23) as usize;
            let mut buf = vec![0.0_f64; len];
            let mut phase = 0.0_f64;
            let drop_dur = 0.145;
            let drop_n = (sr * drop_dur) as usize;
            for (i, slot) in buf.iter_mut().take(drop_n).enumerate() {
                let t = i as f64 / sr;
                let u = (t / drop_dur).clamp(0.0, 1.0);
                // 物理气泡频率随体积收缩急速上扬
                let freq = 490.0 + 960.0 * (u * u * (3.0 - 2.0 * u));
                phase += TAU * freq / sr;
                let attack = if t < 0.004 {
                    0.5 - 0.5 * (PI * t / 0.004).cos()
                } else {
                    1.0
                };
                let env = (-t / 0.044).exp() * (1.0 - u.powi(4));
                *slot += (phase.sin() + 0.18 * (phase * 2.0).sin()) * attack * env;
            }
            // 轻柔二次小水珠泛音
            let ripple = [(1.0, 0.24, 0.030)];
            synthesize_note(&mut buf, 0.088, 0.11, 1480.0, &ripple, 0.004);
            finalize_synth(&buf, 0.78)
        }
        BuiltinSoundPreset::GlassPing => {
            // 水晶轻敲：经典玻璃高纯度泛音（含 2.756× 玻璃模态泛音）
            let mut buf = vec![0.0_f64; (sr * 0.42) as usize];
            let h = [
                (1.0, 0.76, 0.130),
                (2.756, 0.24, 0.055),
                (5.404, 0.07, 0.022),
            ];
            synthesize_note(&mut buf, 0.000, 0.40, 987.77, &h, 0.0025);
            finalize_synth(&buf, 0.76)
        }
        BuiltinSoundPreset::WarmMarimba => {
            // 暖木马林巴：温润双音木琴（E5 → A5，带经典 4× 木条泛音与琴槌瞬态）
            let mut buf = vec![0.0_f64; (sr * 0.42) as usize];
            let h = [
                (1.0, 0.80, 0.105),
                (4.0, 0.18, 0.028),
                (2.75, 0.09, 0.007),
            ];
            synthesize_note(&mut buf, 0.000, 0.25, 659.25, &h, 0.002);
            synthesize_note(&mut buf, 0.115, 0.30, 880.00, &h, 0.002);
            finalize_synth(&buf, 0.80)
        }
        BuiltinSoundPreset::DingDong => {
            // 经典叮咚：沉稳门铃/广播大三度下行双音（E5 → C5）
            let mut buf = vec![0.0_f64; (sr * 0.58) as usize];
            let h = [
                (1.0, 0.76, 0.165),
                (2.0, 0.22, 0.090),
                (3.0, 0.08, 0.048),
            ];
            synthesize_note(&mut buf, 0.000, 0.34, 659.25, &h, 0.004);
            synthesize_note(&mut buf, 0.185, 0.39, 523.25, &h, 0.004);
            finalize_synth(&buf, 0.80)
        }
        BuiltinSoundPreset::SoftBell => {
            // 清脆铜铃：传统小铃铛清亮余韵（A5 基频 + 微失谐金属泛音列）
            let mut buf = vec![0.0_f64; (sr * 0.44) as usize];
            let h = [
                (1.0, 0.70, 0.145),
                (2.0, 0.26, 0.085),
                (2.98, 0.14, 0.052),
                (4.06, 0.07, 0.028),
            ];
            synthesize_note(&mut buf, 0.000, 0.42, 880.00, &h, 0.002);
            finalize_synth(&buf, 0.78)
        }
        BuiltinSoundPreset::MusicBox => {
            // 八音盒：清甜四音琶音（C6 → E6 → G6 → C7）
            let mut buf = vec![0.0_f64; (sr * 0.58) as usize];
            let h = [
                (1.0, 0.74, 0.125),
                (2.0, 0.24, 0.058),
                (3.0, 0.11, 0.026),
            ];
            synthesize_note(&mut buf, 0.000, 0.28, 1046.50, &h, 0.0018);
            synthesize_note(&mut buf, 0.082, 0.28, 1318.51, &h, 0.0018);
            synthesize_note(&mut buf, 0.164, 0.30, 1567.98, &h, 0.0018);
            synthesize_note(&mut buf, 0.246, 0.33, 2093.00, &h, 0.0018);
            finalize_synth(&buf, 0.76)
        }
    }
}

fn cached_builtin_pcm(preset: BuiltinSoundPreset) -> &'static [i16] {
    static CACHE: OnceLock<[Vec<i16>; 8]> = OnceLock::new();
    let all = CACHE.get_or_init(|| {
        [
            build_builtin_sound_pcm(BuiltinSoundPreset::GentleChime),
            build_builtin_sound_pcm(BuiltinSoundPreset::TriTone),
            build_builtin_sound_pcm(BuiltinSoundPreset::WaterDrop),
            build_builtin_sound_pcm(BuiltinSoundPreset::GlassPing),
            build_builtin_sound_pcm(BuiltinSoundPreset::WarmMarimba),
            build_builtin_sound_pcm(BuiltinSoundPreset::DingDong),
            build_builtin_sound_pcm(BuiltinSoundPreset::SoftBell),
            build_builtin_sound_pcm(BuiltinSoundPreset::MusicBox),
        ]
    });
    let idx = match preset {
        BuiltinSoundPreset::GentleChime => 0,
        BuiltinSoundPreset::TriTone => 1,
        BuiltinSoundPreset::WaterDrop => 2,
        BuiltinSoundPreset::GlassPing => 3,
        BuiltinSoundPreset::WarmMarimba => 4,
        BuiltinSoundPreset::DingDong => 5,
        BuiltinSoundPreset::SoftBell => 6,
        BuiltinSoundPreset::MusicBox => 7,
    };
    &all[idx]
}

fn scaled_builtin_audio(preset: BuiltinSoundPreset, volume_pct: u8) -> PcmAudio {
    let base = cached_builtin_pcm(preset);
    let gain = volume_gain(volume_pct);
    let samples = base
        .iter()
        .map(|&s| {
            (f32::from(s) * gain)
                .round()
                .clamp(f32::from(i16::MIN), f32::from(i16::MAX)) as i16
        })
        .collect();
    PcmAudio {
        sample_rate: SYNTH_SAMPLE_RATE,
        channels: 1,
        samples,
    }
}

// ==================== WinMM waveOut 按需独立播放器 ====================

#[cfg(all(windows, not(test)))]
mod win_wave {
    use super::PcmAudio;
    use std::sync::{Arc, Condvar, Mutex};
    use windows::core::PSTR;
    use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
    use windows::Win32::Media::Audio::{
        waveOutClose, waveOutOpen, waveOutPrepareHeader, waveOutReset, waveOutUnprepareHeader,
        waveOutWrite, CALLBACK_EVENT, HWAVEOUT, WAVEFORMATEX, WAVEHDR, WAVE_FORMAT_PCM,
        WAVE_MAPPER, WHDR_DONE,
    };
    use windows::Win32::System::Threading::{
        CreateEventW, ResetEvent, SetEvent, WaitForMultipleObjects,
    };

    struct SharedQueue {
        pending: Mutex<Option<PcmAudio>>,
        cv: Condvar,
        cancel_event_raw: usize,
    }

    pub(super) struct WavePlayer {
        shared: Arc<SharedQueue>,
    }

    impl WavePlayer {
        pub(super) fn new() -> Self {
            let cancel_raw = unsafe {
                CreateEventW(None, false, false, None)
                    .map(|h| h.0 as usize)
                    .unwrap_or(0)
            };
            let shared = Arc::new(SharedQueue {
                pending: Mutex::new(None),
                cv: Condvar::new(),
                cancel_event_raw: cancel_raw,
            });
            let bg = Arc::clone(&shared);
            let _ = std::thread::Builder::new()
                .name("pawkit-island-sound".into())
                .spawn(move || worker_loop(bg));
            Self { shared }
        }

        pub(super) fn enqueue(&self, audio: PcmAudio, interrupt_current: bool) {
            if audio.samples.is_empty() {
                return;
            }
            if let Ok(mut slot) = self.shared.pending.lock() {
                *slot = Some(audio);
                self.shared.cv.notify_one();
            }
            if interrupt_current && self.shared.cancel_event_raw != 0 {
                unsafe {
                    let _ = SetEvent(HANDLE(self.shared.cancel_event_raw as *mut _));
                }
            }
        }
    }

    fn worker_loop(shared: Arc<SharedQueue>) {
        loop {
            let next = {
                let Ok(mut guard) = shared.pending.lock() else {
                    return;
                };
                while guard.is_none() {
                    guard = match shared.cv.wait(guard) {
                        Ok(g) => g,
                        Err(_) => return,
                    };
                }
                guard.take()
            };
            if let Some(audio) = next {
                play_blocking_once(&audio, shared.cancel_event_raw);
            }
        }
    }

    fn play_blocking_once(audio: &PcmAudio, cancel_raw: usize) {
        if audio.samples.is_empty() || audio.channels == 0 || audio.sample_rate == 0 {
            return;
        }
        unsafe {
            if cancel_raw != 0 {
                let _ = ResetEvent(HANDLE(cancel_raw as *mut _));
            }
            let Ok(done_event) = CreateEventW(None, true, false, None) else {
                return;
            };
            let block_align = audio.channels.saturating_mul(2);
            let wfx = WAVEFORMATEX {
                wFormatTag: WAVE_FORMAT_PCM as u16,
                nChannels: audio.channels,
                nSamplesPerSec: audio.sample_rate,
                nAvgBytesPerSec: audio.sample_rate.saturating_mul(u32::from(block_align)),
                nBlockAlign: block_align,
                wBitsPerSample: 16,
                cbSize: 0,
            };
            let mut hwo = HWAVEOUT(std::ptr::null_mut());
            let open_res = waveOutOpen(
                Some(&mut hwo),
                WAVE_MAPPER,
                &wfx,
                done_event.0 as usize,
                0,
                CALLBACK_EVENT,
            );
            if open_res != 0 || hwo.is_invalid() {
                let _ = CloseHandle(done_event);
                return;
            }

            let byte_len = (audio.samples.len() * std::mem::size_of::<i16>()) as u32;
            let mut hdr = WAVEHDR {
                lpData: PSTR(audio.samples.as_ptr() as *mut u8),
                dwBufferLength: byte_len,
                ..Default::default()
            };
            let hdr_size = std::mem::size_of::<WAVEHDR>() as u32;
            if waveOutPrepareHeader(hwo, &mut hdr, hdr_size) == 0 {
                let _ = ResetEvent(done_event);
                if waveOutWrite(hwo, &mut hdr, hdr_size) == 0 {
                    let duration_ms = ((audio.samples.len() as u64 * 1000)
                        / (u64::from(audio.sample_rate) * u64::from(audio.channels)).max(1))
                    .saturating_add(1200)
                    .min(10_000) as u32;
                    let deadline = std::time::Instant::now()
                        + std::time::Duration::from_millis(u64::from(duration_ms));
                    while (std::ptr::read_volatile(std::ptr::addr_of!(hdr.dwFlags)) & WHDR_DONE) == 0
                    {
                        let rem = deadline
                            .saturating_duration_since(std::time::Instant::now())
                            .as_millis() as u32;
                        if rem == 0 {
                            let _ = waveOutReset(hwo);
                            break;
                        }
                        if cancel_raw != 0 {
                            let handles = [done_event, HANDLE(cancel_raw as *mut _)];
                            let wait = WaitForMultipleObjects(&handles, false, rem);
                            if wait.0 == WAIT_OBJECT_0.0 + 1 {
                                let _ = waveOutReset(hwo);
                                break;
                            }
                            if wait != WAIT_OBJECT_0 {
                                let _ = waveOutReset(hwo);
                                break;
                            }
                        } else {
                            let handles = [done_event];
                            let wait = WaitForMultipleObjects(&handles, false, rem);
                            if wait != WAIT_OBJECT_0 {
                                let _ = waveOutReset(hwo);
                                break;
                            }
                        }
                    }
                }
                let _ = waveOutUnprepareHeader(hwo, &mut hdr, hdr_size);
            }
            let _ = waveOutClose(hwo);
            let _ = CloseHandle(done_event);
        }
    }
}

#[cfg(not(all(windows, not(test))))]
mod win_wave {
    use super::PcmAudio;

    pub(super) struct WavePlayer;

    impl WavePlayer {
        pub(super) fn new() -> Self {
            Self
        }

        pub(super) fn enqueue(&self, _audio: PcmAudio, _interrupt_current: bool) {}
    }
}

/// 进程级按需音频播放句柄（完全不依赖 Windows 通知，0 闲置句柄）。
pub struct IslandSoundEngine {
    player: OnceLock<win_wave::WavePlayer>,
}

impl Default for IslandSoundEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl IslandSoundEngine {
    pub const fn new() -> Self {
        Self {
            player: OnceLock::new(),
        }
    }

    pub fn play_audio(&self, audio: PcmAudio, interrupt_current: bool) {
        let player = self.player.get_or_init(win_wave::WavePlayer::new);
        player.enqueue(audio, interrupt_current);
    }

    /// 试听当前配置音效（无视总开关、锁屏与节流，连续点击即时切音）。
    pub fn preview(&self, cfg: &IslandSoundConfig) -> Option<String> {
        let resolved = resolve_sound_audio(cfg, None);
        self.play_audio(resolved.audio, true);
        resolved.fallback_reason
    }
}

// ==================== 免打扰门控与去重节流协调器 ====================

/// 单次提醒发声判定上下文（纯值结构，便于完整单元测试）。
#[derive(Clone, Copy, Debug)]
pub struct SoundGateContext<'a> {
    pub config: &'a IslandSoundConfig,
    pub category: NotifyCategory,
    /// 提醒是否实际被现有规则允许展示（提醒总开关/岛角标开关未关，且可见提醒面允许呈现）。
    pub reminders_surface_active: bool,
    /// 锁屏或显示器息屏。
    pub locked_or_display_off: bool,
    /// 全屏隐藏已生效。
    pub fullscreen_hidden: bool,
    pub now: Instant,
    pub started_at: Instant,
    pub last_played_at: Option<Instant>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SoundDecision {
    Play(IslandSoundCategory),
    SuppressedDisabled,
    SuppressedCategory,
    SuppressedDoNotDisturb,
    SuppressedStartupGrace,
    SuppressedThrottled,
}

/// 纯函数门控：集中校验总开关、现有免打扰规则、类别映射、启动宽限与爆发节流。
pub fn should_play_island_sound(ctx: SoundGateContext<'_>) -> SoundDecision {
    if !ctx.config.enabled {
        return SoundDecision::SuppressedDisabled;
    }
    let Some(sound_cat) = sound_category_for_notify(ctx.category) else {
        return SoundDecision::SuppressedCategory;
    };
    if !ctx.config.categories.is_enabled(sound_cat) {
        return SoundDecision::SuppressedCategory;
    }
    if !ctx.reminders_surface_active || ctx.locked_or_display_off || ctx.fullscreen_hidden {
        return SoundDecision::SuppressedDoNotDisturb;
    }
    if ctx.now.saturating_duration_since(ctx.started_at) < STARTUP_SOUND_GRACE {
        return SoundDecision::SuppressedStartupGrace;
    }
    let min_gap = match sound_cat {
        IslandSoundCategory::SystemStatus => SYSTEM_SOUND_MIN_GAP,
        _ => NORMAL_SOUND_MIN_GAP,
    };
    if let Some(last) = ctx.last_played_at {
        if ctx.now.saturating_duration_since(last) < min_gap {
            return SoundDecision::SuppressedThrottled;
        }
    }
    SoundDecision::Play(sound_cat)
}

/// 持有运行时去重与节流状态的灵动岛提示音协调器。
pub struct IslandSoundCoordinator {
    started_at: Instant,
    handled_dispatches: VecDeque<(String, Instant)>,
    last_played_at: Option<Instant>,
    engine: Arc<Mutex<IslandSoundEngine>>,
}

impl Default for IslandSoundCoordinator {
    fn default() -> Self {
        Self::new()
    }
}

impl IslandSoundCoordinator {
    pub fn new() -> Self {
        Self::new_at(Instant::now())
    }

    pub fn new_at(started_at: Instant) -> Self {
        Self {
            started_at,
            handled_dispatches: VecDeque::with_capacity(32),
            last_played_at: None,
            engine: Arc::new(Mutex::new(IslandSoundEngine::new())),
        }
    }

    /// 观察当前正在展示的活跃提醒：
    /// - 同一 `(dedup_key, dispatched_at)` 只决策一次；
    /// - 在锁屏/息屏/全屏隐藏期间到达的提醒也会记入已处理，退出后绝不补响；
    /// - 放行时异步播放对应提示音。
    #[allow(clippy::too_many_arguments)]
    pub fn observe_active(
        &mut self,
        dedup_key: &str,
        dispatched_at: Instant,
        category: NotifyCategory,
        config: &IslandSoundConfig,
        reminders_surface_active: bool,
        locked_or_display_off: bool,
        fullscreen_hidden: bool,
        now: Instant,
    ) -> Option<SoundDecision> {
        if self
            .handled_dispatches
            .iter()
            .any(|(k, ts)| k == dedup_key && *ts == dispatched_at)
        {
            return None;
        }
        if self.handled_dispatches.len() >= 32 {
            self.handled_dispatches.pop_front();
        }
        self.handled_dispatches
            .push_back((dedup_key.to_owned(), dispatched_at));

        let decision = should_play_island_sound(SoundGateContext {
            config,
            category,
            reminders_surface_active,
            locked_or_display_off,
            fullscreen_hidden,
            now,
            started_at: self.started_at,
            last_played_at: self.last_played_at,
        });
        if let SoundDecision::Play(sound_cat) = decision {
            self.last_played_at = Some(now);
            let resolved = resolve_sound_audio(config, Some(sound_cat));
            if let Ok(eng) = self.engine.lock() {
                eng.play_audio(resolved.audio, false);
            }
        }
        Some(decision)
    }

    /// 立即试听当前选中的提示音（不受总开关与免打扰约束）。
    pub fn preview(&self, config: &IslandSoundConfig) -> Option<String> {
        self.engine
            .lock()
            .ok()
            .and_then(|eng| eng.preview(config))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_test_wav(
        format_tag: u16,
        channels: u16,
        sample_rate: u32,
        bits_per_sample: u16,
        extra_chunk: bool,
        data: &[u8],
    ) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&0u32.to_le_bytes()); // placeholder
        out.extend_from_slice(b"WAVE");
        if extra_chunk {
            out.extend_from_slice(b"JUNK");
            out.extend_from_slice(&4u32.to_le_bytes());
            out.extend_from_slice(&[0u8; 4]);
        }
        out.extend_from_slice(b"fmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&format_tag.to_le_bytes());
        out.extend_from_slice(&channels.to_le_bytes());
        out.extend_from_slice(&sample_rate.to_le_bytes());
        let block_align = channels * (bits_per_sample / 8);
        let byte_rate = sample_rate * u32::from(block_align);
        out.extend_from_slice(&byte_rate.to_le_bytes());
        out.extend_from_slice(&block_align.to_le_bytes());
        out.extend_from_slice(&bits_per_sample.to_le_bytes());
        out.extend_from_slice(b"data");
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(data);
        let riff_size = (out.len() - 8) as u32;
        out[4..8].copy_from_slice(&riff_size.to_le_bytes());
        out
    }

    #[test]
    fn all_eight_classic_builtin_presets_are_valid_non_silent_and_click_free() {
        assert_eq!(BuiltinSoundPreset::ALL.len(), 8);
        for preset in BuiltinSoundPreset::ALL {
            let pcm = build_builtin_sound_pcm(preset);
            assert!(
                pcm.len() >= (SYNTH_SAMPLE_RATE as usize / 6),
                "{preset:?} 音频过短"
            );
            assert!(
                pcm.len() <= SYNTH_SAMPLE_RATE as usize,
                "{preset:?} 音频超过 1 秒"
            );
            let peak = pcm.iter().map(|s| s.unsigned_abs()).max().unwrap_or(0);
            assert!(peak > 12_000, "{preset:?} 音量过低: {peak}");
            assert!(peak < i16::MAX as u16, "{preset:?} 存在削顶失真: {peak}");
            assert_eq!(pcm[0].abs(), 0, "{preset:?} 起始应从零点淡入防爆音");
            assert!(
                pcm.last().copied().unwrap_or(0).abs() < 64,
                "{preset:?} 末尾应平滑归零"
            );
        }
    }

    #[test]
    fn wav_decoder_handles_pcm8_pcm16_pcm24_float32_junk_chunks_and_duration_cap() {
        // 16-bit mono + JUNK chunk
        let mut pcm16 = Vec::new();
        for s in [0i16, 16000, -16000, 8000] {
            pcm16.extend_from_slice(&s.to_le_bytes());
        }
        let wav16 = make_test_wav(1, 1, 44_100, 16, true, &pcm16);
        let dec16 = decode_wav_to_pcm16(&wav16, 100).expect("16-bit WAV 应解码成功");
        assert_eq!(dec16.sample_rate, 44_100);
        assert_eq!(dec16.channels, 1);
        assert_eq!(dec16.samples.len(), 4);
        assert!(dec16.samples[1] > 15_000);

        // 8-bit unsigned stereo
        let wav8 = make_test_wav(1, 2, 22_050, 8, false, &[128, 255, 0, 128]);
        let dec8 = decode_wav_to_pcm16(&wav8, 100).expect("8-bit WAV 应解码成功");
        assert_eq!(dec8.channels, 2);
        assert_eq!(dec8.samples.len(), 4);
        assert!(dec8.samples[1] > 30_000);
        assert!(dec8.samples[2] < -30_000);

        // 24-bit mono
        let wav24 = make_test_wav(1, 1, 48_000, 24, false, &[0x00, 0x00, 0x40, 0x00, 0x00, 0xC0]);
        let dec24 = decode_wav_to_pcm16(&wav24, 100).expect("24-bit WAV 应解码成功");
        assert_eq!(dec24.samples.len(), 2);
        assert!(dec24.samples[0] > 15_000);
        assert!(dec24.samples[1] < -15_000);

        // 32-bit IEEE Float
        let mut f32_bytes = Vec::new();
        for v in [0.5f32, -0.5f32] {
            f32_bytes.extend_from_slice(&v.to_le_bytes());
        }
        let wav_f32 = make_test_wav(3, 1, 44_100, 32, false, &f32_bytes);
        let dec_f32 = decode_wav_to_pcm16(&wav_f32, 50).expect("32-bit Float WAV 应解码成功");
        assert_eq!(dec_f32.samples.len(), 2);
        // 50% 音量增益应明显低于满幅 16384
        assert!(dec_f32.samples[0] > 3_000 && dec_f32.samples[0] < 8_000);

        // 时长超限（10 秒 8kHz 单声道）应截断在 8 秒并在末尾平滑淡出归零
        let long_pcm = [0x00u8, 0x40u8].repeat(8_000 * 10);
        let wav_long = make_test_wav(1, 1, 8_000, 16, false, &long_pcm);
        let dec_long = decode_wav_to_pcm16(&wav_long, 100).expect("超长 WAV 应安全截断");
        assert_eq!(dec_long.samples.len(), 8_000 * 8);
        assert_eq!(dec_long.samples.last().copied(), Some(0));

        // 畸形数据应返回 Err 而不 panic
        assert!(decode_wav_to_pcm16(b"NOT_A_WAV_FILE", 70).is_err());
    }

    #[test]
    fn sound_gate_enforces_default_off_dnd_categories_dedup_no_replay_and_throttle() {
        let t0 = Instant::now();
        let after_grace = t0 + Duration::from_secs(5);
        let mut cfg = IslandSoundConfig::default();

        // 1. 默认关闭
        assert!(!cfg.enabled);
        let mut coord = IslandSoundCoordinator::new_at(t0);
        assert_eq!(
            coord.observe_active(
                "water-1",
                after_grace,
                NotifyCategory::Hydration,
                &cfg,
                true,
                false,
                false,
                after_grace,
            ),
            Some(SoundDecision::SuppressedDisabled)
        );

        // 2. 打开后：健康/待办/验证码/日程默认响，系统状态/聊天/按键默认不响
        cfg.enabled = true;
        assert_eq!(
            coord.observe_active(
                "water-2",
                after_grace,
                NotifyCategory::Hydration,
                &cfg,
                true,
                false,
                false,
                after_grace,
            ),
            Some(SoundDecision::Play(IslandSoundCategory::Health))
        );
        // 相同 (dedup_key, dispatched_at) 不重复响
        assert_eq!(
            coord.observe_active(
                "water-2",
                after_grace,
                NotifyCategory::Hydration,
                &cfg,
                true,
                false,
                false,
                after_grace + Duration::from_secs(3),
            ),
            None
        );
        // 爆发节流（800ms 内连续不同提醒不叠音）
        assert_eq!(
            coord.observe_active(
                "todo-1",
                after_grace + Duration::from_millis(200),
                NotifyCategory::Todo,
                &cfg,
                true,
                false,
                false,
                after_grace + Duration::from_millis(200),
            ),
            Some(SoundDecision::SuppressedThrottled)
        );
        // 超过节流后正常发声
        let t_later = after_grace + Duration::from_secs(2);
        assert_eq!(
            coord.observe_active(
                "otp-1",
                t_later,
                NotifyCategory::MailOtp,
                &cfg,
                true,
                false,
                false,
                t_later,
            ),
            Some(SoundDecision::Play(IslandSoundCategory::MailOtp))
        );

        // 3. 系统状态默认不勾，勾选后可响；但按键类 CapsLock 永远静音
        let t_sys = t_later + Duration::from_secs(3);
        assert_eq!(
            coord.observe_active(
                "net-1",
                t_sys,
                NotifyCategory::Network,
                &cfg,
                true,
                false,
                false,
                t_sys,
            ),
            Some(SoundDecision::SuppressedCategory)
        );
        cfg.categories.system_status = true;
        assert_eq!(
            coord.observe_active(
                "net-2",
                t_sys,
                NotifyCategory::Network,
                &cfg,
                true,
                false,
                false,
                t_sys,
            ),
            Some(SoundDecision::Play(IslandSoundCategory::SystemStatus))
        );
        assert_eq!(
            coord.observe_active(
                "caps-1",
                t_sys + Duration::from_secs(2),
                NotifyCategory::CapsLock,
                &cfg,
                true,
                false,
                false,
                t_sys + Duration::from_secs(2),
            ),
            Some(SoundDecision::SuppressedCategory)
        );

        // 4. 锁屏/息屏、全屏隐藏、提醒总开关关闭时均静默，且退出全屏/解锁后同一条提醒绝不补响
        let t_dnd = t_sys + Duration::from_secs(5);
        assert_eq!(
            coord.observe_active(
                "cal-fullscreen",
                t_dnd,
                NotifyCategory::CalendarMeeting,
                &cfg,
                true,
                false,
                true,
                t_dnd,
            ),
            Some(SoundDecision::SuppressedDoNotDisturb)
        );
        // 退出全屏后同一条提醒不会补响
        assert_eq!(
            coord.observe_active(
                "cal-fullscreen",
                t_dnd,
                NotifyCategory::CalendarMeeting,
                &cfg,
                true,
                false,
                false,
                t_dnd + Duration::from_secs(10),
            ),
            None
        );
        // 锁屏静音
        assert_eq!(
            coord.observe_active(
                "cal-locked",
                t_dnd + Duration::from_secs(12),
                NotifyCategory::CalendarMeeting,
                &cfg,
                true,
                true,
                false,
                t_dnd + Duration::from_secs(12),
            ),
            Some(SoundDecision::SuppressedDoNotDisturb)
        );
        // 提醒总开关关闭静音
        assert_eq!(
            coord.observe_active(
                "cal-surface-off",
                t_dnd + Duration::from_secs(15),
                NotifyCategory::CalendarMeeting,
                &cfg,
                false,
                false,
                false,
                t_dnd + Duration::from_secs(15),
            ),
            Some(SoundDecision::SuppressedDoNotDisturb)
        );
    }

    #[test]
    fn missing_custom_or_local_wav_gracefully_falls_back_to_builtin_preset() {
        let mut cfg = IslandSoundConfig {
            source: IslandSoundSource::CustomPath,
            custom_wav_path: r"Z:\nonexistent-pawkit-sound\alert.wav".into(),
            builtin_preset: BuiltinSoundPreset::DingDong,
            ..IslandSoundConfig::default()
        };

        let resolved = resolve_sound_audio(&cfg, None);
        assert!(resolved.fallback_reason.is_some());
        assert!(!resolved.audio.samples.is_empty());
        assert_eq!(resolved.audio.sample_rate, SYNTH_SAMPLE_RATE);

        // 本地目录存在有效 WAV 时能正确扫描并解码加载
        let temp_dir = std::env::temp_dir().join(format!(
            "pawkit-sounds-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&temp_dir);
        std::fs::create_dir_all(&temp_dir).unwrap();
        let wav = make_test_wav(1, 1, 44_100, 16, false, &[0, 40, 0, 60, 0, 20]);
        std::fs::write(temp_dir.join("ding.wav"), &wav).unwrap();
        std::fs::write(temp_dir.join("readme.txt"), b"ignore").unwrap();

        let listed = list_local_sound_files_in(&temp_dir);
        assert_eq!(listed, vec!["ding.wav".to_string()]);

        cfg.source = IslandSoundSource::LocalDir;
        cfg.local_file = "ding.wav".into();
        let ok = resolve_sound_audio_in(&cfg, None, &temp_dir);
        assert!(ok.fallback_reason.is_none());
        assert_eq!(ok.audio.samples.len(), 3);
        assert_eq!(inspect_sound_config_in(&cfg, &temp_dir), SoundPathCheck::Ok);

        let _ = std::fs::remove_dir_all(&temp_dir);
    }
}
