//! UTC calendar windows used by the ledger (day / month boundaries).

use time::{Date, Month, OffsetDateTime, Time};

use crate::policy::BudgetWindow;

const MS_PER_DAY: u64 = 86_400_000;

/// Floor `now` to the start of its UTC day/month window.
pub fn window_start_unix_ms(window: BudgetWindow, now_unix_ms: u64) -> u64 {
    let current = datetime(now_unix_ms);
    let date = match window {
        BudgetWindow::Day => current.date(),
        BudgetWindow::Month => current
            .date()
            .replace_day(1)
            .unwrap_or_else(|_| current.date()),
    };
    unix_ms(date.with_time(Time::MIDNIGHT).assume_utc().unix_timestamp())
}

/// Exclusive end of the window that starts at `window_start`.
pub fn window_end_unix_ms(window: BudgetWindow, window_start_unix_ms: u64) -> u64 {
    match window {
        BudgetWindow::Day => window_start_unix_ms.saturating_add(MS_PER_DAY),
        BudgetWindow::Month => {
            let date = datetime(window_start_unix_ms).date();
            let (year, month) = match date.month() {
                Month::January => (date.year(), Month::February),
                Month::February => (date.year(), Month::March),
                Month::March => (date.year(), Month::April),
                Month::April => (date.year(), Month::May),
                Month::May => (date.year(), Month::June),
                Month::June => (date.year(), Month::July),
                Month::July => (date.year(), Month::August),
                Month::August => (date.year(), Month::September),
                Month::September => (date.year(), Month::October),
                Month::October => (date.year(), Month::November),
                Month::November => (date.year(), Month::December),
                Month::December => (date.year() + 1, Month::January),
            };
            let first = Date::from_calendar_date(year, month, 1)
                .expect("first day of a calendar month is always valid");
            unix_ms(
                first
                    .with_time(Time::MIDNIGHT)
                    .assume_utc()
                    .unix_timestamp(),
            )
        }
    }
}

fn datetime(unix_ms: u64) -> OffsetDateTime {
    let secs = (unix_ms / 1000).min(i64::MAX as u64) as i64;
    OffsetDateTime::from_unix_timestamp(secs).unwrap_or(OffsetDateTime::UNIX_EPOCH)
}

fn unix_ms(secs: i64) -> u64 {
    (secs.max(0) as u64).saturating_mul(1000)
}

#[cfg(test)]
mod tests {
    use super::*;

    // 2026-12-13T12:24:05Z
    const NOW: u64 = 1_797_164_645_000;

    #[test]
    fn day_window_floors_to_utc_midnight() {
        let start = window_start_unix_ms(BudgetWindow::Day, NOW);
        assert_eq!(start, 1_797_120_000_000); // 2026-12-13T00:00:00Z
        assert_eq!(
            window_end_unix_ms(BudgetWindow::Day, start) - start,
            86_400_000
        );
    }

    #[test]
    fn month_window_floors_to_first_day() {
        let start = window_start_unix_ms(BudgetWindow::Month, NOW);
        assert_eq!(start, 1_796_083_200_000); // 2026-12-01T00:00:00Z
        assert_eq!(
            window_end_unix_ms(BudgetWindow::Month, start),
            1_798_761_600_000 // 2027-01-01T00:00:00Z
        );
    }

    #[test]
    fn month_window_handles_year_rollover_and_leap_february() {
        let feb = window_start_unix_ms(BudgetWindow::Month, 1_772_236_800_000); // 2026-02-28
        assert_eq!(feb, 1_769_904_000_000); // 2026-02-01
        assert_eq!(
            window_end_unix_ms(BudgetWindow::Month, feb),
            1_772_323_200_000 // 2026-03-01
        );
        let leap = window_start_unix_ms(BudgetWindow::Month, 1_707_955_200_000); // 2024-02-15
        assert_eq!(leap, 1_706_745_600_000); // 2024-02-01
        assert_eq!(
            window_end_unix_ms(BudgetWindow::Month, leap),
            1_709_251_200_000 // 2024-03-01 (29 days)
        );
    }
}
