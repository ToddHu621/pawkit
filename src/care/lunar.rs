//! 1900–2100 年公历转农历月日工具（零外部依赖，用于顶部胶囊时间组件展示如「十月二十」）。

use chrono::NaiveDate;

/// 1900–2100 年农历压缩表（与天文台历表一致）：
/// - bit 0..=3：闰月月份（0 表示无闰月）
/// - bit 4..=15：农历 1..=12 月大小月标志（1 = 30 天，0 = 29 天，bit 15 为正月）
/// - bit 16：闰月大小标志（1 = 30 天，0 = 29 天）
const LUNAR_INFO: [u32; 201] = [
    0x04bd8, 0x04ae0, 0x0a570, 0x054d5, 0x0d260, 0x0d950, 0x16554, 0x056a0, 0x09ad0, 0x055d2,
    0x04ae0, 0x0a5b6, 0x0a4d0, 0x0d250, 0x1d255, 0x0b540, 0x0d6a0, 0x0ada2, 0x095b0, 0x14977,
    0x04970, 0x0a4b0, 0x0b4b5, 0x06a50, 0x06d40, 0x1ab54, 0x02b60, 0x09570, 0x052f2, 0x04970,
    0x06566, 0x0d4a0, 0x0ea50, 0x06e95, 0x05ad0, 0x02b60, 0x186e3, 0x092e0, 0x1c8d7, 0x0c950,
    0x0d4a0, 0x1d8a6, 0x0b550, 0x056a0, 0x1a5b4, 0x025d0, 0x092d0, 0x0d2b2, 0x0a950, 0x0b557,
    0x06ca0, 0x0b550, 0x15355, 0x04da0, 0x0a5b0, 0x14573, 0x052b0, 0x0a9a8, 0x0e950, 0x06aa0,
    0x0aea6, 0x0ab50, 0x04b60, 0x0aae4, 0x0a570, 0x05260, 0x0f263, 0x0d950, 0x05b57, 0x056a0,
    0x096d0, 0x04dd5, 0x04ad0, 0x0a4d0, 0x0d4d4, 0x0d250, 0x0d558, 0x0b540, 0x0b6a0, 0x195a6,
    0x095b0, 0x049b0, 0x0a974, 0x0a4b0, 0x0b27a, 0x06a50, 0x06d40, 0x0af46, 0x0ab60, 0x09570,
    0x04af5, 0x04970, 0x064b0, 0x074a3, 0x0ea50, 0x06b58, 0x05ac0, 0x0ab60, 0x096d5, 0x092e0,
    0x0c960, 0x0d954, 0x0d4a0, 0x0da50, 0x07552, 0x056a0, 0x0abb7, 0x025d0, 0x092d0, 0x0cab5,
    0x0a950, 0x0b4a0, 0x0baa4, 0x0ad50, 0x055d9, 0x04ba0, 0x0a5b0, 0x15176, 0x052b0, 0x0a930,
    0x07954, 0x06aa0, 0x0ad50, 0x05b52, 0x04b60, 0x0a6e6, 0x0a4e0, 0x0d260, 0x0ea65, 0x0d530,
    0x05aa0, 0x076a3, 0x096d0, 0x04afb, 0x04ad0, 0x0a4d0, 0x1d0b6, 0x0d250, 0x0d520, 0x0dd45,
    0x0b5a0, 0x056d0, 0x055b2, 0x049b0, 0x0a577, 0x0a4b0, 0x0aa50, 0x1b255, 0x06d20, 0x0ada0,
    0x14b63, 0x09370, 0x049f8, 0x04970, 0x064b0, 0x168a6, 0x0ea50, 0x06b20, 0x1a6c4, 0x0aae0,
    0x092e0, 0x0d2e3, 0x0c960, 0x0d557, 0x0d4a0, 0x0da50, 0x05d55, 0x056a0, 0x0a6d0, 0x055d4,
    0x052d0, 0x0a9b8, 0x0a950, 0x0b4a0, 0x0b6a6, 0x0ad50, 0x055a0, 0x0aba4, 0x0a5b0, 0x052b0,
    0x0b273, 0x06930, 0x07337, 0x06aa0, 0x0ad50, 0x14b55, 0x04b60, 0x0a570, 0x054e4, 0x0d160,
    0x0e968, 0x0d520, 0x0daa0, 0x16aa6, 0x056d0, 0x04ae0, 0x0a9d4, 0x0a2d0, 0x0d150, 0x0f252,
    0x0d520,
];

const LUNAR_MONTHS: [&str; 12] = [
    "正月", "二月", "三月", "四月", "五月", "六月", "七月", "八月", "九月", "十月", "冬月",
    "腊月",
];

const LUNAR_DAYS: [&str; 30] = [
    "初一", "初二", "初三", "初四", "初五", "初六", "初七", "初八", "初九", "初十", "十一",
    "十二", "十三", "十四", "十五", "十六", "十七", "十八", "十九", "二十", "廿一", "廿二",
    "廿三", "廿四", "廿五", "廿六", "廿七", "廿八", "廿九", "三十",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LunarDate {
    pub year: i32,
    pub month: u8,
    pub day: u8,
    pub is_leap: bool,
}

fn lunar_year_days(year: usize) -> i64 {
    let info = LUNAR_INFO[year - 1900];
    let mut sum = 348_i64;
    for bit in 4..=15 {
        if (info & (1 << bit)) != 0 {
            sum += 1;
        }
    }
    if (info & 0x0f) != 0 {
        sum += if (info & 0x10000) != 0 { 30 } else { 29 };
    }
    sum
}

/// 将公历 `NaiveDate`（1900-01-31 至 2100-12-31）转换为农历年月日。
pub fn solar_to_lunar(date: NaiveDate) -> Option<LunarDate> {
    let base = NaiveDate::from_ymd_opt(1900, 1, 31)?;
    let mut offset = date.signed_duration_since(base).num_days();
    if offset < 0 {
        return None;
    }

    let mut ly = 1900usize;
    while ly <= 2100 {
        let days = lunar_year_days(ly);
        if offset < days {
            break;
        }
        offset -= days;
        ly += 1;
    }
    if ly > 2100 {
        return None;
    }

    let info = LUNAR_INFO[ly - 1900];
    let leap = (info & 0x0f) as u8;
    for m in 1u8..=12 {
        let days = if (info & (0x10000 >> m)) != 0 { 30 } else { 29 };
        if offset < days {
            return Some(LunarDate {
                year: ly as i32,
                month: m,
                day: (offset + 1) as u8,
                is_leap: false,
            });
        }
        offset -= days;

        if leap == m {
            let leap_days = if (info & 0x10000) != 0 { 30 } else { 29 };
            if offset < leap_days {
                return Some(LunarDate {
                    year: ly as i32,
                    month: m,
                    day: (offset + 1) as u8,
                    is_leap: true,
                });
            }
            offset -= leap_days;
        }
    }

    None
}

/// 格式化为中文农历月日（如「十月二十」「正月初一」「闰六月初一」）。
pub fn format_lunar_month_day(date: NaiveDate) -> Option<String> {
    let l = solar_to_lunar(date)?;
    let month_str = LUNAR_MONTHS[(l.month - 1) as usize];
    let day_str = LUNAR_DAYS[(l.day - 1) as usize];
    if l.is_leap {
        Some(format!("闰{month_str}{day_str}"))
    } else {
        Some(format!("{month_str}{day_str}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn solar_to_lunar_matches_known_dates_and_leap_months() {
        let d = |y, m, day| NaiveDate::from_ymd_opt(y, m, day).unwrap();
        assert_eq!(format_lunar_month_day(d(2024, 2, 10)).as_deref(), Some("正月初一"));
        assert_eq!(format_lunar_month_day(d(2025, 1, 29)).as_deref(), Some("正月初一"));
        assert_eq!(format_lunar_month_day(d(2025, 7, 24)).as_deref(), Some("六月三十"));
        assert_eq!(format_lunar_month_day(d(2025, 7, 25)).as_deref(), Some("闰六月初一"));
        assert_eq!(format_lunar_month_day(d(2025, 8, 22)).as_deref(), Some("闰六月廿九"));
        assert_eq!(format_lunar_month_day(d(2025, 8, 23)).as_deref(), Some("七月初一"));
        assert_eq!(format_lunar_month_day(d(2025, 10, 21)).as_deref(), Some("九月初一"));
        assert_eq!(format_lunar_month_day(d(2026, 2, 16)).as_deref(), Some("腊月廿九"));
        assert_eq!(format_lunar_month_day(d(2026, 2, 17)).as_deref(), Some("正月初一"));
        assert_eq!(format_lunar_month_day(d(2026, 11, 28)).as_deref(), Some("十月二十"));
        assert_eq!(format_lunar_month_day(d(2026, 11, 29)).as_deref(), Some("十月廿一"));
        assert_eq!(format_lunar_month_day(d(2027, 2, 6)).as_deref(), Some("正月初一"));
        assert_eq!(format_lunar_month_day(d(2028, 1, 26)).as_deref(), Some("正月初一"));

        // 验证 2025 全年 365 天（含闰六月及闰后各月）均单调递增且唯一合法
        let mut seen = HashSet::new();
        let mut prev: Option<LunarDate> = None;
        let mut cur = d(2025, 1, 1);
        for _ in 0..365 {
            let lunar = solar_to_lunar(cur).expect("2025 date must convert");
            assert!(
                (1..=12).contains(&lunar.month),
                "invalid lunar month for {cur}: {lunar:?}"
            );
            assert!(
                (1..=30).contains(&lunar.day),
                "invalid lunar day for {cur}: {lunar:?}"
            );
            assert!(format_lunar_month_day(cur).is_some());
            let key = (lunar.year, lunar.month, lunar.is_leap, lunar.day);
            assert!(seen.insert(key), "duplicate lunar date at {cur}: {lunar:?}");
            if let Some(p) = prev {
                let prev_key = (p.year, p.month, p.is_leap, p.day);
                assert!(
                    key > prev_key,
                    "non-monotonic lunar date at {cur}: {p:?} -> {lunar:?}"
                );
                let valid_step = if lunar.year == p.year
                    && lunar.month == p.month
                    && lunar.is_leap == p.is_leap
                {
                    lunar.day == p.day + 1
                } else {
                    lunar.day == 1
                        && (p.day == 29 || p.day == 30)
                        && ((lunar.year == p.year
                            && lunar.month == p.month
                            && !p.is_leap
                            && lunar.is_leap)
                            || (lunar.year == p.year
                                && lunar.month == p.month + 1
                                && !lunar.is_leap)
                            || (lunar.year == p.year + 1
                                && p.month == 12
                                && lunar.month == 1
                                && !lunar.is_leap))
                };
                assert!(valid_step, "invalid lunar step at {cur}: {p:?} -> {lunar:?}");
            }
            prev = Some(lunar);
            cur = cur.succ_opt().unwrap();
        }
        assert_eq!(seen.len(), 365);
    }
}
