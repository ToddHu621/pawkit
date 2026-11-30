//! 统一系统本地时钟源：在 Windows 上直读内核 `GetLocalTime` 与 `GetTimeZoneInformation`，
//! 确保顶部胶囊、日历、农历和待办与 Windows 任务栏时钟（含手动改时间、切时区与夏令时偏移）100% 同步。

use chrono::{DateTime, FixedOffset, Local, Timelike};
use std::time::Duration;

#[cfg(windows)]
mod win_clock {
    use chrono::{FixedOffset, NaiveDate, NaiveDateTime, NaiveTime};

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct SystemTime {
        year: u16,
        month: u16,
        day_of_week: u16,
        day: u16,
        hour: u16,
        minute: u16,
        second: u16,
        milliseconds: u16,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct TimeZoneInformation {
        bias: i32,
        standard_name: [u16; 32],
        standard_date: SystemTime,
        standard_bias: i32,
        daylight_name: [u16; 32],
        daylight_date: SystemTime,
        daylight_bias: i32,
    }

    impl Default for TimeZoneInformation {
        fn default() -> Self {
            Self {
                bias: 0,
                standard_name: [0; 32],
                standard_date: SystemTime::default(),
                standard_bias: 0,
                daylight_name: [0; 32],
                daylight_date: SystemTime::default(),
                daylight_bias: 0,
            }
        }
    }

    const TIME_ZONE_ID_STANDARD: u32 = 1;
    const TIME_ZONE_ID_DAYLIGHT: u32 = 2;
    const TIME_ZONE_ID_INVALID: u32 = 0xFFFF_FFFF;

    #[link(name = "kernel32")]
    extern "system" {
        fn GetLocalTime(lp_system_time: *mut SystemTime);
        fn GetTimeZoneInformation(lp_time_zone_information: *mut TimeZoneInformation) -> u32;
    }

    pub(super) fn read_windows_local_clock() -> Option<(NaiveDateTime, FixedOffset)> {
        let mut st = SystemTime::default();
        let mut tzi = TimeZoneInformation::default();
        let tz_id = unsafe {
            GetLocalTime(&mut st);
            GetTimeZoneInformation(&mut tzi)
        };
        if tz_id == TIME_ZONE_ID_INVALID {
            return None;
        }
        let date = NaiveDate::from_ymd_opt(
            i32::from(st.year),
            u32::from(st.month),
            u32::from(st.day),
        )?;
        let time = NaiveTime::from_hms_milli_opt(
            u32::from(st.hour),
            u32::from(st.minute),
            u32::from(st.second),
            u32::from(st.milliseconds),
        )?;
        let extra_bias = match tz_id {
            TIME_ZONE_ID_DAYLIGHT => tzi.daylight_bias,
            TIME_ZONE_ID_STANDARD => tzi.standard_bias,
            _ => 0,
        };
        // Win32 定义：UTC = LocalTime + (Bias + StandardBias/DaylightBias)（单位：分钟）
        let total_bias_mins = tzi.bias.checked_add(extra_bias)?;
        let offset_east_secs = total_bias_mins.checked_neg()?.checked_mul(60)?;
        let offset = FixedOffset::east_opt(offset_east_secs)?;
        Some((NaiveDateTime::new(date, time), offset))
    }
}

/// 读取与电脑任务栏时钟完全一致的本地时间与实时时区偏移。
pub fn local_now() -> DateTime<Local> {
    #[cfg(windows)]
    {
        if let Some((naive_local, offset)) = win_clock::read_windows_local_clock() {
            let naive_utc = naive_local - offset;
            return DateTime::<Local>::from_naive_utc_and_offset(naive_utc, offset);
        }
    }
    Local::now()
}

/// 将时区偏移格式化为紧凑人类可读标签（如 `UTC+8`、`UTC-5`、`UTC+5:30`、`UTC`）。
pub fn format_utc_offset(offset: FixedOffset) -> String {
    let total_secs = offset.local_minus_utc();
    if total_secs == 0 {
        return "UTC".to_owned();
    }
    let sign = if total_secs >= 0 { '+' } else { '-' };
    let abs_mins = total_secs.unsigned_abs() / 60;
    let hours = abs_mins / 60;
    let mins = abs_mins % 60;
    if mins == 0 {
        format!("UTC{sign}{hours}")
    } else {
        format!("UTC{sign}{hours}:{mins:02}")
    }
}

/// 计算下一次时钟整秒或整分跳变前的精准唤醒间隔，保证胶囊始终与任务栏时钟同步翻页。
pub fn next_clock_tick_wait(now: DateTime<Local>, show_seconds: bool) -> Duration {
    let sub_ms = now.timestamp_subsec_millis().min(999) as u64;
    if show_seconds {
        Duration::from_millis(1000_u64.saturating_sub(sub_ms) + 15)
    } else {
        let secs_left = 60_u64.saturating_sub(u64::from(now.second().min(59)));
        let ms_left = (secs_left * 1000).saturating_sub(sub_ms);
        Duration::from_millis(ms_left + 40)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Datelike, NaiveDate};

    #[test]
    fn format_utc_offset_handles_integer_fractional_and_zero_offsets() {
        assert_eq!(format_utc_offset(FixedOffset::east_opt(0).unwrap()), "UTC");
        assert_eq!(
            format_utc_offset(FixedOffset::east_opt(8 * 3600).unwrap()),
            "UTC+8"
        );
        assert_eq!(
            format_utc_offset(FixedOffset::west_opt(5 * 3600).unwrap()),
            "UTC-5"
        );
        assert_eq!(
            format_utc_offset(FixedOffset::east_opt(5 * 3600 + 30 * 60).unwrap()),
            "UTC+5:30"
        );
        assert_eq!(
            format_utc_offset(FixedOffset::west_opt(3 * 3600 + 30 * 60).unwrap()),
            "UTC-3:30"
        );
    }

    #[test]
    fn local_now_matches_system_wall_clock_and_computes_exact_tick_waits() {
        let win_now = local_now();
        let chrono_now = Local::now();
        assert!(
            (win_now.timestamp() - chrono_now.timestamp()).abs() <= 2,
            "system_clock::local_now 应与本机时钟一致: win={win_now}, chrono={chrono_now}"
        );
        assert_eq!(win_now.date_naive().year(), chrono_now.date_naive().year());

        let fixed = FixedOffset::east_opt(8 * 3600).unwrap();
        let sample_naive = NaiveDate::from_ymd_opt(2026, 11, 30)
            .unwrap()
            .and_hms_milli_opt(11, 45, 20, 250)
            .unwrap();
        let sample = DateTime::<Local>::from_naive_utc_and_offset(sample_naive - fixed, fixed);
        assert_eq!(
            next_clock_tick_wait(sample, true),
            Duration::from_millis(765)
        );
        assert_eq!(
            next_clock_tick_wait(sample, false),
            Duration::from_millis(39_790)
        );
    }
}
