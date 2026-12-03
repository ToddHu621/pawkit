//! 纯数学音量曲线、步进算法与设备名解析工具（完整对齐 Bolume / EarTrumpet 语义）。

use super::{
    VolumeMixerConfig, VolumeStepAlgorithm, LOG_MIN_DB, MAX_STEP_DB, MAX_STEP_PERCENT, MIN_STEP_DB,
    MIN_STEP_PERCENT,
};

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
