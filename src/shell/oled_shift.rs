//! OLED 防烧屏像素偏移：停靠胶囊收起静止时沿自由轴缓慢平移若干物理像素，
//! 减轻常驻时间、电量等静态元素的像素停留痕迹；默认关闭且绝不修改用户保存位置。
//!
//! 顶部停靠仅沿 X 轴移动，左右停靠仅沿 Y 轴移动，确保贴边一侧始终严丝合缝。

use std::time::{Duration, Instant};

/// 单方向最大偏移（物理像素）。
pub const MAX_SHIFT: i32 = 3;
/// 每步平移的时间间隔。
pub const STEP: Duration = Duration::from_secs(45);
/// 一个完整往返周期的步数：0 -> +MAX -> 0 -> -MAX -> 0。
pub const CYCLE: u32 = MAX_SHIFT as u32 * 4;

/// 计算给定运行时长对应的三角波偏移（物理像素）：
/// `0 -> 1 -> ... -> MAX_SHIFT -> ... -> -MAX_SHIFT -> ... -> 0`。
pub fn offset(elapsed: Duration) -> i32 {
    let max = MAX_SHIFT as i128;
    if max <= 0 {
        return 0;
    }
    let period = max * 4;
    let step = (elapsed.as_millis() / STEP.as_millis()) as i128;
    let phase = step.rem_euclid(period);
    if phase <= max {
        phase as i32
    } else if phase <= max * 3 {
        (max * 2 - phase) as i32
    } else {
        (phase - period) as i32
    }
}

/// 返回当前应应用的物理像素偏移 `(dx, dy)`；`enabled == false` 时恒为 `(0, 0)`。
/// 顶部停靠仅沿 X 轴移动，侧边停靠仅沿 Y 轴移动，避免与屏幕边缘脱缝。
pub fn shift(enabled: bool, is_side: bool, elapsed: Duration) -> (i32, i32) {
    if !enabled {
        return (0, 0);
    }
    let px = offset(elapsed);
    if is_side {
        (0, px)
    } else {
        (px, 0)
    }
}

/// 单帧平滑收敛：每个轴每次最多移动 1 个物理像素，避免展开/关闭或切换后突跳。
pub fn toward(current: (i32, i32), target: (i32, i32)) -> (i32, i32) {
    #[inline]
    fn step_axis(from: i32, to: i32) -> i32 {
        from + (to - from).clamp(-1, 1)
    }
    (step_axis(current.0, target.0), step_axis(current.1, target.1))
}

/// 仅在收起、未拖拽且未编辑文本时允许更新偏移。
pub fn should_move(expanded: bool, dragging: bool, editing: bool) -> bool {
    !expanded && !dragging && !editing
}

/// 距离下一次步进还需等待的时长，用于按需调度下一次重绘而非高频轮询。
pub fn until_next_step(elapsed: Duration) -> Duration {
    let step_ms = STEP.as_millis();
    let left_ms = (step_ms - (elapsed.as_millis() % step_ms)) as u64;
    Duration::from_millis(left_ms.clamp(150, step_ms as u64))
}

/// 浮动停靠窗口的 OLED 像素偏移平滑状态机。
#[derive(Debug)]
pub struct OledShiftState {
    started_at: Instant,
    current: (i32, i32),
}

impl Default for OledShiftState {
    fn default() -> Self {
        Self {
            started_at: Instant::now(),
            current: (0, 0),
        }
    }
}

impl OledShiftState {
    /// 推进一步偏移，返回 `(当前物理像素偏移, 建议的下次重绘等待时长)`。
    #[allow(clippy::too_many_arguments)]
    pub fn advance(
        &mut self,
        enabled: bool,
        is_docked: bool,
        is_side: bool,
        expanded: bool,
        dragging: bool,
        editing: bool,
        now: Instant,
    ) -> ((i32, i32), Option<Duration>) {
        if !is_docked {
            self.current = (0, 0);
            return ((0, 0), None);
        }
        let elapsed = now.saturating_duration_since(self.started_at);
        if !enabled {
            if self.current != (0, 0) {
                self.current = toward(self.current, (0, 0));
                return (self.current, Some(Duration::from_millis(16)));
            }
            return ((0, 0), None);
        }
        if !should_move(expanded, dragging, editing) {
            return (self.current, None);
        }
        let target = shift(true, is_side, elapsed);
        if self.current != target {
            self.current = toward(self.current, target);
            let wait = if self.current != target {
                Duration::from_millis(16)
            } else {
                until_next_step(elapsed)
            };
            (self.current, Some(wait))
        } else {
            (self.current, Some(until_next_step(elapsed)))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn triangle_walk_steps_one_pixel_and_covers_full_range() {
        let mut prev = offset(Duration::ZERO);
        assert_eq!(prev, 0);
        let mut lo = prev;
        let mut hi = prev;
        for step_idx in 1..=CYCLE * 2 {
            let cur = offset(STEP * step_idx);
            assert_eq!((cur - prev).abs(), 1, "step {step_idx}: {prev} -> {cur}");
            lo = lo.min(cur);
            hi = hi.max(cur);
            prev = cur;
        }
        assert_eq!((lo, hi), (-MAX_SHIFT, MAX_SHIFT));
        assert_eq!(offset(STEP * CYCLE), 0);
        assert!(offset(Duration::MAX).abs() <= MAX_SHIFT);
    }

    #[test]
    fn shift_uses_free_axis_only_and_zeros_when_disabled() {
        let peak = STEP * MAX_SHIFT as u32;
        assert_eq!(shift(true, false, peak), (MAX_SHIFT, 0));
        assert_eq!(shift(true, true, peak), (0, MAX_SHIFT));
        assert_eq!(shift(false, false, peak), (0, 0));
        assert_eq!(shift(false, true, peak), (0, 0));
    }

    #[test]
    fn toward_converges_one_pixel_per_frame() {
        let mut cur = (3, -2);
        let mut steps = 0;
        while cur != (0, 0) && steps < 10 {
            let next = toward(cur, (0, 0));
            assert!((next.0 - cur.0).abs() <= 1);
            assert!((next.1 - cur.1).abs() <= 1);
            cur = next;
            steps += 1;
        }
        assert_eq!(cur, (0, 0));
        assert_eq!(steps, 3);
        assert_eq!(toward((0, 0), (0, 0)), (0, 0));
    }

    #[test]
    fn should_move_pauses_on_interaction_and_boundary_wait_is_bounded() {
        assert!(should_move(false, false, false));
        assert!(!should_move(true, false, false));
        assert!(!should_move(false, true, false));
        assert!(!should_move(false, false, true));

        assert_eq!(until_next_step(Duration::ZERO), STEP);
        assert_eq!(
            until_next_step(STEP * 2 + Duration::from_secs(1)),
            Duration::from_secs(44)
        );
        let near = until_next_step(STEP - Duration::from_millis(20));
        assert!(near >= Duration::from_millis(150) && near <= STEP);
    }
}
