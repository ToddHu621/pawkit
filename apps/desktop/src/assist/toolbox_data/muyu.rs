//! 电子敲木鱼数据模型与纯 Rust 合成敲击音效（含 45ms 节流与 WinMM 异步播放）。

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicU64, Ordering};

pub const MUYU_PHRASE_PRESETS: [&str; 6] = [
    "功德 +1",
    "Bug -1",
    "烦恼 -1",
    "暴富 +1",
    "涨停 +1",
    "好运 +1",
];

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MuyuStore {
    pub total_count: u64,
    pub today_count: u64,
    pub today_date: String,
    pub phrase_idx: usize,
    pub sound_enabled: bool,
    pub auto_interval_ms: u32,
    #[serde(default)]
    pub show_in_capsule: bool,
}

impl Default for MuyuStore {
    fn default() -> Self {
        Self {
            total_count: 0,
            today_count: 0,
            today_date: String::new(),
            phrase_idx: 0,
            sound_enabled: true,
            auto_interval_ms: 1000,
            show_in_capsule: false,
        }
    }
}

impl MuyuStore {
    pub fn sanitize(&mut self) {
        self.phrase_idx %= MUYU_PHRASE_PRESETS.len();
        self.auto_interval_ms = self.auto_interval_ms.clamp(350, 5000);
    }

    pub fn sync_day(&mut self, today: NaiveDate) {
        let key = today.format("%Y-%m-%d").to_string();
        if self.today_date != key {
            self.today_date = key;
            self.today_count = 0;
        }
    }

    pub fn knock(&mut self, today: NaiveDate) -> u64 {
        self.sync_day(today);
        self.today_count = self.today_count.saturating_add(1);
        self.total_count = self.total_count.saturating_add(1);
        self.today_count
    }

    pub fn reset_today(&mut self, today: NaiveDate) {
        self.today_date = today.format("%Y-%m-%d").to_string();
        self.today_count = 0;
    }

    pub fn phrase(&self) -> &'static str {
        MUYU_PHRASE_PRESETS[self.phrase_idx % MUYU_PHRASE_PRESETS.len()]
    }

    pub fn cycle_phrase(&mut self) -> &'static str {
        self.phrase_idx = (self.phrase_idx + 1) % MUYU_PHRASE_PRESETS.len();
        self.phrase()
    }
}

/// 合成清脆温润的檀木敲木鱼音效（单声道 16-bit 44.1kHz PCM，约 160ms，含标准 44 字节 RIFF/WAVE 头）。
pub fn build_muyu_knock_wav() -> Vec<u8> {
    use std::f64::consts::{PI, TAU};

    const SAMPLE_RATE: u32 = 44_100;
    const DURATION_MS: u32 = 160;
    const NUM_SAMPLES: usize = (SAMPLE_RATE * DURATION_MS / 1000) as usize;
    const DATA_BYTES: u32 = (NUM_SAMPLES * 2) as u32;

    let mut wav = Vec::with_capacity(44 + DATA_BYTES as usize);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + DATA_BYTES).to_le_bytes());
    wav.extend_from_slice(b"WAVE");
    wav.extend_from_slice(b"fmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
    wav.extend_from_slice(&(SAMPLE_RATE * 2).to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&DATA_BYTES.to_le_bytes());

    let sr = f64::from(SAMPLE_RATE);
    let total_secs = f64::from(DURATION_MS) / 1000.0;
    let tail_start = total_secs - 0.012;
    let mut phase0 = 0.0_f64;
    let mut phase1 = 0.0_f64;
    let mut phase2 = 0.0_f64;
    let mut phase_mallet = 0.0_f64;

    for i in 0..NUM_SAMPLES {
        let t = i as f64 / sr;
        let attack = if t < 0.004 {
            0.5 - 0.5 * (PI * t / 0.004).cos()
        } else {
            1.0
        };
        let release = if t > tail_start {
            let u = ((t - tail_start) / 0.012).clamp(0.0, 1.0);
            0.5 + 0.5 * (PI * u).cos()
        } else {
            1.0
        };

        let f0 = 470.0 + 70.0 * (-t / 0.022).exp();
        phase0 += TAU * f0 / sr;
        phase1 += TAU * 990.0 / sr;
        phase2 += TAU * 1540.0 / sr;
        phase_mallet += TAU * 2260.0 / sr;

        let body = 0.68 * (-t / 0.042).exp() * phase0.sin();
        let wood_mid = 0.34 * (-t / 0.024).exp() * phase1.sin();
        let wood_hi = 0.16 * (-t / 0.013).exp() * phase2.sin();
        let mallet = 0.14 * (-t / 0.005).exp() * phase_mallet.sin();

        let raw = (body + wood_mid + wood_hi + mallet) * attack * release;
        let soft = (raw * 1.15).tanh() * 0.80;
        let sample = (soft * f64::from(i16::MAX))
            .round()
            .clamp(f64::from(i16::MIN), f64::from(i16::MAX)) as i16;
        wav.extend_from_slice(&sample.to_le_bytes());
    }
    wav
}

const MUYU_AUDIO_MIN_GAP_MS: u64 = 45;
static MUYU_AUDIO_LAST_STAMP_MS: AtomicU64 = AtomicU64::new(0);

pub(super) fn try_acquire_muyu_audio_slot_in(cell: &AtomicU64, now_ms: u64) -> bool {
    let stamped = now_ms.saturating_add(100);
    let mut prev = cell.load(Ordering::Acquire);
    loop {
        if prev != 0 && stamped.saturating_sub(prev) < MUYU_AUDIO_MIN_GAP_MS {
            return false;
        }
        match cell.compare_exchange_weak(prev, stamped, Ordering::AcqRel, Ordering::Acquire) {
            Ok(_) => return true,
            Err(actual) => prev = actual,
        }
    }
}

/// 异步节流播放清脆木鱼敲击音效（`>= 45ms` 最小间隔防高频连点阻塞 UI 线程 WinMM 调用）。
#[cfg(all(windows, not(test)))]
pub fn play_muyu_knock_async() {
    use std::sync::OnceLock;
    use windows::core::PCSTR;
    use windows::Win32::Media::Audio::{PlaySoundA, SND_ASYNC, SND_MEMORY, SND_NODEFAULT};

    static MUYU_EPOCH: OnceLock<std::time::Instant> = OnceLock::new();
    let now_ms = MUYU_EPOCH
        .get_or_init(std::time::Instant::now)
        .elapsed()
        .as_millis() as u64;
    if !try_acquire_muyu_audio_slot_in(&MUYU_AUDIO_LAST_STAMP_MS, now_ms) {
        return;
    }

    static MUYU_WAV: OnceLock<Vec<u8>> = OnceLock::new();
    let wav = MUYU_WAV.get_or_init(build_muyu_knock_wav);
    // SAFETY: `wav` 拥有 `'static` 生命周期且包含标准 44 字节 RIFF/WAVE 头与完整 PCM 数据，
    // 配合 `SND_MEMORY | SND_ASYNC | SND_NODEFAULT` 供系统异步只读播放，内存地址永不失效。
    unsafe {
        let _ = PlaySoundA(
            PCSTR(wav.as_ptr()),
            None,
            SND_MEMORY | SND_ASYNC | SND_NODEFAULT,
        );
    }
}

#[cfg(not(all(windows, not(test))))]
pub fn play_muyu_knock_async() {
    let _ = &MUYU_AUDIO_LAST_STAMP_MS;
    let _ = try_acquire_muyu_audio_slot_in;
}

/// 兼容旧签名的木鱼音效触发入口（委派至带 45ms 节流保护的 `play_muyu_knock_async`）。
pub fn play_muyu_knock_sound() {
    play_muyu_knock_async();
}
