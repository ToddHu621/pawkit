//! 免点击鼠标抚摸识别状态机（1:1 复刻 `Petting.cs` 的防瞬移、防抖、头背滞回与往返顺毛计数）。

#[derive(Clone, Debug, Default)]
pub struct Petting {
    approach: f64,
    away: f64,
    zone_hold: f64,
    last_point: [f64; 2],
    was_near: bool,
    travel: f64,
    direction: i8,
    pub energy: f64,
    pub strokes: u32,
    pub engaged: bool,
    pub head: bool,
    pub time: f64,
}

impl Petting {
    pub fn update_in_place(&mut self, near_cat: bool, near_head: bool, dragging: bool, dt: f64) {
        self.update(self.last_point, near_cat, near_head, dragging, dt);
    }

    /// 更新抚摸状态，返回本次是否新增了顺毛往返次数（可用于每日摸摸统计）。
    pub fn update(
        &mut self,
        point: [f64; 2],
        near_cat: bool,
        near_head: bool,
        dragging: bool,
        dt: f64,
    ) -> u32 {
        let dt = dt.clamp(0.0, 1.0);
        if dragging {
            self.clear();
            return 0;
        }
        let before_strokes = self.strokes;
        let mut speed = 0.0;
        if near_cat && self.was_near && dt > 0.0001 {
            let dx = point[0] - self.last_point[0];
            let dy = point[1] - self.last_point[1];
            let distance = (dx * dx + dy * dy).sqrt();
            // 忽略光标远距离瞬移，只响应真实顺毛滑动
            if distance < 65.0 {
                speed = (distance / dt).min(350.0);
                let dominant = if dx.abs() >= dy.abs() { dx } else { dy };
                let next = if dominant > 0.0 {
                    1i8
                } else if dominant < 0.0 {
                    -1i8
                } else {
                    0i8
                };
                if next != 0 && self.direction != 0 && next != self.direction && self.travel > 10.0
                {
                    self.strokes += 1;
                    self.travel = 0.0;
                }
                if next != 0 {
                    self.direction = next;
                }
                self.travel += distance;
            }
        }
        self.last_point = point;
        self.was_near = near_cat;
        self.energy += ((speed / 100.0).min(1.0) - self.energy) * (1.0 - (-dt / 0.28).exp());

        if near_cat {
            self.away = 0.0;
            self.approach += dt;
            if !self.engaged && self.approach >= 0.08 {
                self.engaged = true;
                self.head = near_head;
                self.time = 0.0;
                self.zone_hold = 0.0;
            }
            if self.engaged && self.head != near_head {
                self.zone_hold += dt;
                if self.zone_hold > 0.35 {
                    self.head = near_head;
                    self.zone_hold = 0.0;
                }
            } else {
                self.zone_hold = 0.0;
            }
        } else {
            self.approach = 0.0;
            self.away += dt;
            if self.away > 0.32 {
                self.clear();
                return 0;
            }
        }

        if self.engaged {
            self.time += dt;
        }
        self.strokes.saturating_sub(before_strokes)
    }

    pub fn clear(&mut self) {
        self.engaged = false;
        self.approach = 0.0;
        self.away = 0.0;
        self.time = 0.0;
        self.zone_hold = 0.0;
        self.was_near = false;
        self.energy = 0.0;
        self.travel = 0.0;
        self.direction = 0;
    }
}
