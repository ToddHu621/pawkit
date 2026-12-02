//! 秒表运行态（纯内存高精度计时器，支持开始/暂停、无限计次、最快/最慢高亮与剪贴板导出）。

use std::time::{Duration, Instant};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StopwatchLap {
    pub index: usize,
    pub split: Duration,
    pub total: Duration,
}

#[derive(Clone, Debug, Default)]
pub struct StopwatchState {
    pub running: bool,
    started_at: Option<Instant>,
    accumulated: Duration,
    pub laps: Vec<StopwatchLap>,
}

impl StopwatchState {
    pub fn elapsed(&self) -> Duration {
        self.elapsed_at(Instant::now())
    }

    pub fn elapsed_at(&self, now: Instant) -> Duration {
        match (self.running, self.started_at) {
            (true, Some(start)) => self.accumulated + now.saturating_duration_since(start),
            _ => self.accumulated,
        }
    }

    pub fn start_or_pause(&mut self) {
        self.start_or_pause_at(Instant::now());
    }

    pub fn start_or_pause_at(&mut self, now: Instant) {
        if self.running {
            self.accumulated = self.elapsed_at(now);
            self.started_at = None;
            self.running = false;
        } else {
            self.started_at = Some(now);
            self.running = true;
        }
    }

    pub fn record_lap(&mut self) {
        self.record_lap_at(Instant::now());
    }

    pub fn record_lap_at(&mut self, now: Instant) {
        let total = self.elapsed_at(now);
        let prev_total = self.laps.last().map_or(Duration::ZERO, |l| l.total);
        let split = total.saturating_sub(prev_total);
        let index = self.laps.len() + 1;
        self.laps.push(StopwatchLap {
            index,
            split,
            total,
        });
    }

    pub fn reset(&mut self) {
        self.running = false;
        self.started_at = None;
        self.accumulated = Duration::ZERO;
        self.laps.clear();
    }

    /// 当计次 >= 2 条时返回 `(最快计次索引, 最慢计次索引)`（按单圈耗时 `split` 比较）。
    pub fn fastest_slowest_lap_indices(&self) -> (Option<usize>, Option<usize>) {
        if self.laps.len() < 2 {
            return (None, None);
        }
        let fastest = self
            .laps
            .iter()
            .enumerate()
            .min_by_key(|(_, l)| l.split)
            .map(|(i, _)| i);
        let slowest = self
            .laps
            .iter()
            .enumerate()
            .max_by_key(|(_, l)| l.split)
            .map(|(i, _)| i);
        if fastest == slowest {
            (None, None)
        } else {
            (fastest, slowest)
        }
    }

    /// 导出可粘贴至聊天的计时记录文本。
    pub fn format_laps_report(&self) -> String {
        let mut lines = vec![format!("秒表总计：{}", format_stopwatch_duration(self.elapsed()))];
        for lap in &self.laps {
            lines.push(format!(
                "计次 #{:02}  单段 {}  累计 {}",
                lap.index,
                format_stopwatch_duration(lap.split),
                format_stopwatch_duration(lap.total)
            ));
        }
        lines.join("\n")
    }
}

/// 格式化高精度秒表读数（`< 1 小时` 为 `MM:SS.cc`，`>= 1 小时` 为 `H:MM:SS.cc`）。
pub fn format_stopwatch_duration(dur: Duration) -> String {
    let total_cs = (dur.as_millis() / 10) as u64;
    let cs = total_cs % 100;
    let total_secs = total_cs / 100;
    let secs = total_secs % 60;
    let mins = (total_secs / 60) % 60;
    let hours = total_secs / 3600;
    if hours > 0 {
        format!("{hours}:{mins:02}:{secs:02}.{cs:02}")
    } else {
        format!("{mins:02}:{secs:02}.{cs:02}")
    }
}
