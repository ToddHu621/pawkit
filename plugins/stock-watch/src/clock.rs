//! China A-share trading session clock (Asia/Shanghai) and adaptive polling policy.

use crate::model::TradingSession;
use chrono::{DateTime, Datelike, NaiveDate, Timelike, Weekday};
use chrono_tz::Asia::Shanghai;

/// Embedded China A-share weekday market closure dates (2025-2027).
/// Weekends (Sat/Sun) are always closed regardless of domestic adjusted workdays.
const CN_MARKET_HOLIDAYS: &[(i32, u32, u32)] = &[
    // 2025
    (2025, 1, 1),
    (2025, 1, 28),
    (2025, 1, 29),
    (2025, 1, 30),
    (2025, 1, 31),
    (2025, 2, 3),
    (2025, 2, 4),
    (2025, 4, 4),
    (2025, 5, 1),
    (2025, 5, 2),
    (2025, 5, 5),
    (2025, 6, 2),
    (2025, 10, 1),
    (2025, 10, 2),
    (2025, 10, 3),
    (2025, 10, 6),
    (2025, 10, 7),
    (2025, 10, 8),
    // 2026
    (2026, 1, 1),
    (2026, 1, 2),
    (2026, 2, 16),
    (2026, 2, 17),
    (2026, 2, 18),
    (2026, 2, 19),
    (2026, 2, 20),
    (2026, 2, 23),
    (2026, 4, 6),
    (2026, 5, 1),
    (2026, 5, 4),
    (2026, 5, 5),
    (2026, 6, 19),
    (2026, 9, 25),
    (2026, 10, 1),
    (2026, 10, 2),
    (2026, 10, 5),
    (2026, 10, 6),
    (2026, 10, 7),
    // 2027
    (2027, 1, 1),
    (2027, 2, 5),
    (2027, 2, 8),
    (2027, 2, 9),
    (2027, 2, 10),
    (2027, 2, 11),
    (2027, 4, 5),
    (2027, 5, 3),
    (2027, 5, 4),
    (2027, 5, 5),
    (2027, 6, 9),
    (2027, 9, 15),
    (2027, 10, 1),
    (2027, 10, 4),
    (2027, 10, 5),
    (2027, 10, 6),
    (2027, 10, 7),
];

/// Returns true if the given Shanghai calendar date is an embedded CN A-share holiday.
pub fn is_cn_market_holiday(date: NaiveDate) -> bool {
    let key = (date.year(), date.month(), date.day());
    CN_MARKET_HOLIDAYS.contains(&key)
}

/// Returns whether the embedded holiday calendar covers `year`.
pub fn has_holiday_calendar_for_year(year: i32) -> bool {
    (2025..=2027).contains(&year)
}

/// Converts a Unix timestamp into an `Asia/Shanghai` calendar date.
pub fn shanghai_date(now_unix: i64) -> Option<NaiveDate> {
    DateTime::from_timestamp(now_unix, 0).map(|dt| dt.with_timezone(&Shanghai).date_naive())
}

/// Classifies a Unix timestamp into a China A-share `TradingSession` in `Asia/Shanghai`.
/// Returns `TradingSession::Unknown` only when `now_unix` is not a valid timestamp.
pub fn classify_session(now_unix: i64) -> TradingSession {
    let Some(utc) = DateTime::from_timestamp(now_unix, 0) else {
        return TradingSession::Unknown;
    };
    let local = utc.with_timezone(&Shanghai);
    match local.weekday() {
        Weekday::Sat | Weekday::Sun => return TradingSession::Weekend,
        _ => {}
    }

    if is_cn_market_holiday(local.date_naive()) {
        return TradingSession::Holiday;
    }

    let mins = local.hour() * 60 + local.minute();
    if (9 * 60 + 15..9 * 60 + 30).contains(&mins) {
        TradingSession::PreMarket
    } else if (9 * 60 + 30..11 * 60 + 30).contains(&mins) {
        TradingSession::Morning
    } else if (11 * 60 + 30..13 * 60).contains(&mins) {
        TradingSession::MiddayBreak
    } else if (13 * 60..15 * 60).contains(&mins) {
        TradingSession::Afternoon
    } else {
        TradingSession::Closed
    }
}

/// Computes the next quote poll interval in seconds based on session, visibility, and
/// whether post-close calibration has already completed.
///
/// - Neither panel nor capsule visible -> `None` (no polling).
/// - Trading (`PreMarket`/`Morning`/`Afternoon`): `15s` if `panel_visible`, `30s` if only `capsule_visible`.
/// - `MiddayBreak`: `60s` while visible (if `!post_close_calibrated` or awaiting 13:00 resume).
/// - `Closed`/`Weekend`/`Holiday`/`Unknown`: one calibration fetch when `!post_close_calibrated`, then `None`.
pub fn poll_interval_secs(
    session: TradingSession,
    panel_visible: bool,
    capsule_visible: bool,
    post_close_calibrated: bool,
) -> Option<u64> {
    if !panel_visible && !capsule_visible {
        return None;
    }

    match session {
        TradingSession::PreMarket | TradingSession::Morning | TradingSession::Afternoon => {
            if panel_visible {
                Some(15)
            } else {
                Some(30)
            }
        }
        TradingSession::MiddayBreak => Some(60),
        TradingSession::Closed
        | TradingSession::Weekend
        | TradingSession::Holiday
        | TradingSession::Unknown => {
            if post_close_calibrated {
                None
            } else {
                Some(5)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn shanghai_unix(year: i32, month: u32, day: u32, hour: u32, min: u32, sec: u32) -> i64 {
        Shanghai
            .with_ymd_and_hms(year, month, day, hour, min, sec)
            .single()
            .expect("valid shanghai datetime")
            .timestamp()
    }

    #[test]
    fn classify_session_covers_all_intraday_and_closed_windows() {
        // 2026-11-26 is a Thursday (regular trading day)
        assert_eq!(
            classify_session(shanghai_unix(2026, 11, 26, 9, 14, 59)),
            TradingSession::Closed
        );
        assert_eq!(
            classify_session(shanghai_unix(2026, 11, 26, 9, 15, 0)),
            TradingSession::PreMarket
        );
        assert_eq!(
            classify_session(shanghai_unix(2026, 11, 26, 9, 29, 59)),
            TradingSession::PreMarket
        );
        assert_eq!(
            classify_session(shanghai_unix(2026, 11, 26, 9, 30, 0)),
            TradingSession::Morning
        );
        assert_eq!(
            classify_session(shanghai_unix(2026, 11, 26, 11, 29, 59)),
            TradingSession::Morning
        );
        assert_eq!(
            classify_session(shanghai_unix(2026, 11, 26, 11, 30, 0)),
            TradingSession::MiddayBreak
        );
        assert_eq!(
            classify_session(shanghai_unix(2026, 11, 26, 12, 59, 59)),
            TradingSession::MiddayBreak
        );
        assert_eq!(
            classify_session(shanghai_unix(2026, 11, 26, 13, 0, 0)),
            TradingSession::Afternoon
        );
        assert_eq!(
            classify_session(shanghai_unix(2026, 11, 26, 14, 59, 59)),
            TradingSession::Afternoon
        );
        assert_eq!(
            classify_session(shanghai_unix(2026, 11, 26, 15, 0, 0)),
            TradingSession::Closed
        );
    }

    #[test]
    fn classify_session_handles_weekends_holidays_and_invalid_timestamp() {
        // 2026-11-28 is Saturday, 2026-11-29 is Sunday
        assert_eq!(
            classify_session(shanghai_unix(2026, 11, 28, 10, 0, 0)),
            TradingSession::Weekend
        );
        assert_eq!(
            classify_session(shanghai_unix(2026, 11, 29, 14, 0, 0)),
            TradingSession::Weekend
        );
        // National Day holiday (Thursday 2026-10-01)
        assert_eq!(
            classify_session(shanghai_unix(2026, 10, 1, 10, 0, 0)),
            TradingSession::Holiday
        );
        // Invalid timestamp -> Unknown
        assert_eq!(classify_session(i64::MAX), TradingSession::Unknown);
    }

    #[test]
    fn poll_interval_respects_visibility_session_and_calibration() {
        // Hidden -> always None
        assert_eq!(poll_interval_secs(TradingSession::Morning, false, false, false), None);
        assert_eq!(poll_interval_secs(TradingSession::Closed, false, false, false), None);

        // Trading: 15s panel, 30s capsule-only
        assert_eq!(poll_interval_secs(TradingSession::PreMarket, true, false, false), Some(15));
        assert_eq!(poll_interval_secs(TradingSession::Morning, true, true, false), Some(15));
        assert_eq!(poll_interval_secs(TradingSession::Afternoon, false, true, false), Some(30));

        // MiddayBreak: 60s when visible
        assert_eq!(poll_interval_secs(TradingSession::MiddayBreak, true, false, false), Some(60));
        assert_eq!(poll_interval_secs(TradingSession::MiddayBreak, false, true, true), Some(60));

        // Closed / Weekend / Holiday: one calibration fetch, then None
        for s in [
            TradingSession::Closed,
            TradingSession::Weekend,
            TradingSession::Holiday,
        ] {
            assert!(poll_interval_secs(s, true, false, false).is_some());
            assert_eq!(poll_interval_secs(s, true, false, true), None);
        }
    }
}
