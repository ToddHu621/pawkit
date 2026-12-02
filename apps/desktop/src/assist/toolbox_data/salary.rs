//! 实时每秒收入数据模型（支持常规白班、24:00 班次、跨零点夜班与加班计薪）。

use chrono::Timelike;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SalaryConfig {
    pub monthly_salary: f64,
    pub work_days_per_month: f64,
    pub start_time: String,
    pub end_time: String,
    pub count_overtime: bool,
    #[serde(default)]
    pub show_in_capsule: bool,
}

impl Default for SalaryConfig {
    fn default() -> Self {
        Self {
            monthly_salary: 10_000.0,
            work_days_per_month: 21.75,
            start_time: "09:00".to_string(),
            end_time: "18:00".to_string(),
            count_overtime: false,
            show_in_capsule: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SalaryDayPhase {
    BeforeWork,
    Working,
    AfterWork,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SalarySnapshot {
    pub phase: SalaryDayPhase,
    pub earned_today: f64,
    pub daily_salary: f64,
    pub hourly_rate: f64,
    pub per_second: f64,
    pub progress: f32,
    pub remaining_secs: i64,
}

impl SalaryConfig {
    pub fn parse_hhmm_secs(text: &str) -> Option<u32> {
        let normalized = text.trim().replace('：', ":");
        let mut parts = normalized.split(':');
        let h_str = parts.next()?.trim();
        let m_str = parts.next()?.trim();
        if parts.next().is_some()
            || h_str.is_empty()
            || m_str.is_empty()
            || !h_str.bytes().all(|b| b.is_ascii_digit())
            || !m_str.bytes().all(|b| b.is_ascii_digit())
        {
            return None;
        }
        let h: u32 = h_str.parse().ok()?;
        let m: u32 = m_str.parse().ok()?;
        if h == 24 && m == 0 {
            return Some(86_400);
        }
        if h > 23 || m > 59 {
            return None;
        }
        Some(h * 3600 + m * 60)
    }

    pub fn format_hhmm(secs: u32) -> String {
        if secs >= 86_400 {
            return "24:00".to_string();
        }
        let total_mins = secs / 60;
        let h = total_mins / 60;
        let m = total_mins % 60;
        format!("{h:02}:{m:02}")
    }

    /// 计算班次有效总秒数（同时支持常规白班与跨零点夜班，如 `22:00`–`06:00` 或 `18:00`–`24:00`）。
    /// 合法班次需 `start != end` 且总跨度在 `10 分钟..=24 小时` 之间。
    pub fn shift_span_secs(start: u32, end: u32) -> Option<u32> {
        if start > 86_400 || end > 86_400 || start == end {
            return None;
        }
        let span = if end > start {
            end - start
        } else {
            86_400 - start + end
        };
        (600..=86_400).contains(&span).then_some(span)
    }

    pub fn sanitize(&mut self) {
        if self.monthly_salary.is_finite() {
            self.monthly_salary = self.monthly_salary.clamp(100.0, 10_000_000.0);
        } else {
            self.monthly_salary = 10_000.0;
        }
        if self.work_days_per_month.is_finite() {
            self.work_days_per_month = self.work_days_per_month.clamp(1.0, 31.0);
        } else {
            self.work_days_per_month = 21.75;
        }
        let start_secs = Self::parse_hhmm_secs(&self.start_time).unwrap_or(9 * 3600);
        let end_secs = Self::parse_hhmm_secs(&self.end_time).unwrap_or(18 * 3600);
        if Self::shift_span_secs(start_secs, end_secs).is_some() {
            self.start_time = Self::format_hhmm(start_secs);
            self.end_time = Self::format_hhmm(end_secs);
        } else {
            self.start_time = "09:00".to_string();
            self.end_time = "18:00".to_string();
        }
    }

    pub fn work_duration_secs(&self) -> f64 {
        let raw_start = Self::parse_hhmm_secs(&self.start_time).unwrap_or(9 * 3600);
        let raw_end = Self::parse_hhmm_secs(&self.end_time).unwrap_or(18 * 3600);
        f64::from(Self::shift_span_secs(raw_start, raw_end).unwrap_or(9 * 3600))
    }

    pub fn daily_salary(&self) -> f64 {
        let salary = if self.monthly_salary.is_finite() {
            self.monthly_salary.clamp(100.0, 10_000_000.0)
        } else {
            10_000.0
        };
        let days = if self.work_days_per_month.is_finite() {
            self.work_days_per_month.clamp(1.0, 31.0)
        } else {
            21.75
        };
        salary / days
    }

    pub fn hourly_rate(&self) -> f64 {
        self.daily_salary() / (self.work_duration_secs() / 3600.0)
    }

    pub fn per_second(&self) -> f64 {
        self.daily_salary() / self.work_duration_secs()
    }

    pub fn compute_at(&self, now: chrono::DateTime<chrono::Local>) -> SalarySnapshot {
        let t = now.time();
        let now_secs = f64::from(t.num_seconds_from_midnight())
            + (f64::from(t.nanosecond().min(999_999_999)) / 1_000_000_000.0);
        let raw_start = Self::parse_hhmm_secs(&self.start_time).unwrap_or(9 * 3600);
        let raw_end = Self::parse_hhmm_secs(&self.end_time).unwrap_or(18 * 3600);
        let (start_u, end_u, span_u) = match Self::shift_span_secs(raw_start, raw_end) {
            Some(span) => (raw_start, raw_end, span),
            None => (9 * 3600, 18 * 3600, 9 * 3600),
        };
        let start = f64::from(start_u);
        let end = f64::from(end_u);
        let dur = f64::from(span_u);
        let daily = self.daily_salary();
        let per_sec = daily / dur;
        let hourly = daily / (dur / 3600.0);

        if end > start {
            if now_secs < start {
                SalarySnapshot {
                    phase: SalaryDayPhase::BeforeWork,
                    earned_today: 0.0,
                    daily_salary: daily,
                    hourly_rate: hourly,
                    per_second: per_sec,
                    progress: 0.0,
                    remaining_secs: (start - now_secs).ceil().max(0.0) as i64,
                }
            } else if now_secs <= end {
                let elapsed = now_secs - start;
                SalarySnapshot {
                    phase: SalaryDayPhase::Working,
                    earned_today: (elapsed * per_sec).clamp(0.0, daily),
                    daily_salary: daily,
                    hourly_rate: hourly,
                    per_second: per_sec,
                    progress: (elapsed / dur).clamp(0.0, 1.0) as f32,
                    remaining_secs: (end - now_secs).ceil().max(0.0) as i64,
                }
            } else {
                let earned_today = if self.count_overtime {
                    ((now_secs - start) * per_sec).max(daily)
                } else {
                    daily
                };
                SalarySnapshot {
                    phase: SalaryDayPhase::AfterWork,
                    earned_today,
                    daily_salary: daily,
                    hourly_rate: hourly,
                    per_second: per_sec,
                    progress: 1.0,
                    remaining_secs: (now_secs - end).floor().max(0.0) as i64,
                }
            }
        } else if now_secs >= start || now_secs <= end {
            // 跨零点夜班（如 22:00 -> 06:00）：工作区间横跨午夜
            let elapsed = if now_secs >= start {
                now_secs - start
            } else {
                (86_400.0 - start) + now_secs
            };
            SalarySnapshot {
                phase: SalaryDayPhase::Working,
                earned_today: (elapsed * per_sec).clamp(0.0, daily),
                daily_salary: daily,
                hourly_rate: hourly,
                per_second: per_sec,
                progress: (elapsed / dur).clamp(0.0, 1.0) as f32,
                remaining_secs: (dur - elapsed).ceil().max(0.0) as i64,
            }
        } else {
            let mid = end + (start - end) * 0.5;
            if now_secs <= mid {
                let after_secs = now_secs - end;
                let earned_today = if self.count_overtime {
                    ((dur + after_secs) * per_sec).max(daily)
                } else {
                    daily
                };
                SalarySnapshot {
                    phase: SalaryDayPhase::AfterWork,
                    earned_today,
                    daily_salary: daily,
                    hourly_rate: hourly,
                    per_second: per_sec,
                    progress: 1.0,
                    remaining_secs: after_secs.floor().max(0.0) as i64,
                }
            } else {
                SalarySnapshot {
                    phase: SalaryDayPhase::BeforeWork,
                    earned_today: 0.0,
                    daily_salary: daily,
                    hourly_rate: hourly,
                    per_second: per_sec,
                    progress: 0.0,
                    remaining_secs: (start - now_secs).ceil().max(0.0) as i64,
                }
            }
        }
    }
}
