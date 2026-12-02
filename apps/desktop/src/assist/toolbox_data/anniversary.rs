//! 纪念日与倒数日数据模型（含 2 月 29 日闰年安全折算与宽松日期解析）。

use super::gen_toolbox_id;
use chrono::{Datelike, Local, NaiveDate};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnniversaryKind {
    #[default]
    Love,
    Birthday,
    Life,
    Pet,
    Countdown,
}

impl AnniversaryKind {
    pub const ALL: [Self; 5] = [
        Self::Love,
        Self::Birthday,
        Self::Life,
        Self::Pet,
        Self::Countdown,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Love => "纪念",
            Self::Birthday => "生日",
            Self::Life => "重要",
            Self::Pet => "萌宠",
            Self::Countdown => "倒数",
        }
    }

    pub fn accent_rgb(self) -> [u8; 3] {
        match self {
            Self::Love => [0xF4, 0x3F, 0x5E],
            Self::Birthday => [0xF5, 0x9E, 0x0B],
            Self::Life => [0x38, 0xBD, 0xF8],
            Self::Pet => [0x10, 0xB9, 0x81],
            Self::Countdown => [0xA8, 0x55, 0xF7],
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AnniversaryItem {
    pub id: String,
    pub title: String,
    /// ISO 日期字符串 `YYYY-MM-DD`。
    pub date: String,
    /// 是否按阳历每年循环（如生日、恋爱/结婚周年）。
    pub repeat_yearly: bool,
    pub kind: AnniversaryKind,
    pub pinned: bool,
    pub note: String,
}

impl Default for AnniversaryItem {
    fn default() -> Self {
        Self {
            id: gen_toolbox_id("anniv"),
            title: String::new(),
            date: Local::now().format("%Y-%m-%d").to_string(),
            repeat_yearly: true,
            kind: AnniversaryKind::Love,
            pinned: false,
            note: String::new(),
        }
    }
}

/// 某条纪念日相对于 `today` 的精确日历计算结果。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AnniversaryCalc {
    pub origin_date: NaiveDate,
    pub is_today: bool,
    /// 若起始日已过去或就是今天，表示已过去的天数（`>= 0`）。
    pub days_since: Option<i64>,
    /// 距离下一次（或目标日）的天数：`> 0` 表示还有 N 天，`0` 表示今天，`< 0` 表示非循环且已过去 `|N|` 天。
    pub days_until_next: i64,
    /// 每年循环且起始日在过去时，下一次（或今天）对应的第 N 周年。
    pub next_year_count: Option<u32>,
}

/// 宽松解析用户输入的日期（支持 `YYYY-MM-DD` / `YYYY/MM/DD` / `YYYY.MM.DD` / `YYYY年M月D日`）。
pub fn parse_flexible_date(raw: &str) -> Option<NaiveDate> {
    let cleaned = raw
        .trim()
        .replace(['/', '.', '年', '月'], "-")
        .replace('日', "");
    let parts: Vec<&str> = cleaned.split('-').filter(|p| !p.is_empty()).collect();
    if parts.len() != 3 {
        return None;
    }
    let y: i32 = parts[0].trim().parse().ok()?;
    let m: u32 = parts[1].trim().parse().ok()?;
    let d: u32 = parts[2].trim().parse().ok()?;
    if !(1900..=2200).contains(&y) {
        return None;
    }
    NaiveDate::from_ymd_opt(y, m, d)
}

/// 计算指定年份中对应 `(month, day)` 的有效阳历日期（2 月 29 日在平年折算为 2 月 28 日）。
pub(super) fn yearly_date_in_year(year: i32, month: u32, day: u32) -> NaiveDate {
    if let Some(d) = NaiveDate::from_ymd_opt(year, month, day) {
        d
    } else if month == 2 && day == 29 {
        NaiveDate::from_ymd_opt(year, 2, 28).expect("valid Feb 28")
    } else {
        NaiveDate::from_ymd_opt(year, month, 1).expect("valid first of month")
    }
}

impl AnniversaryItem {
    pub fn compute(&self, today: NaiveDate) -> Option<AnniversaryCalc> {
        let origin = parse_flexible_date(&self.date)?;
        let diff_origin = today.signed_duration_since(origin).num_days();
        let days_since = (diff_origin >= 0).then_some(diff_origin);

        if !self.repeat_yearly {
            let days_until = origin.signed_duration_since(today).num_days();
            return Some(AnniversaryCalc {
                origin_date: origin,
                is_today: days_until == 0,
                days_since,
                days_until_next: days_until,
                next_year_count: None,
            });
        }

        // 每年循环：若起始日在未来，则下一次就是起始日本身；否则找今年或明年的周年日
        if origin > today {
            let days_until = origin.signed_duration_since(today).num_days();
            return Some(AnniversaryCalc {
                origin_date: origin,
                is_today: false,
                days_since: None,
                days_until_next: days_until,
                next_year_count: None,
            });
        }

        let this_year = yearly_date_in_year(today.year(), origin.month(), origin.day());
        let next_occ = if this_year >= today {
            this_year
        } else {
            yearly_date_in_year(today.year() + 1, origin.month(), origin.day())
        };
        let days_until = next_occ.signed_duration_since(today).num_days();
        let years = (next_occ.year() - origin.year()).max(0) as u32;
        Some(AnniversaryCalc {
            origin_date: origin,
            is_today: days_until == 0,
            days_since,
            days_until_next: days_until,
            next_year_count: (years > 0).then_some(years),
        })
    }

    /// 生成主徽章文字（如 `"就是今天"` / `"还有 12 天"` / `"已 365 天"`）。
    pub fn primary_badge(&self, today: NaiveDate) -> String {
        let Some(c) = self.compute(today) else {
            return "日期无效".to_string();
        };
        if c.is_today {
            if let Some(yr) = c.next_year_count {
                format!("第{yr}周年")
            } else {
                "就是今天".to_string()
            }
        } else if c.days_until_next > 0 {
            format!("还有 {} 天", c.days_until_next)
        } else {
            format!("已 {} 天", (-c.days_until_next).max(1))
        }
    }

    /// 生成副说明文字（如 `"2024-08-15 · 已 837 天 · 将满 3 周年"`）。
    pub fn subtitle(&self, today: NaiveDate) -> String {
        let Some(c) = self.compute(today) else {
            return self.date.clone();
        };
        let mut parts = vec![c.origin_date.format("%Y-%m-%d").to_string()];
        if let Some(since) = c.days_since.filter(|&d| d > 0) {
            if self.repeat_yearly {
                parts.push(format!("已 {since} 天"));
            }
        }
        if let Some(yr) = c.next_year_count.filter(|_| !c.is_today) {
            parts.push(format!("将满 {yr} 周年"));
        } else if self.repeat_yearly {
            parts.push("每年".to_string());
        }
        parts.join(" · ")
    }
}
