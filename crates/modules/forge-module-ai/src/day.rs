//! UTC calendar helpers for AI usage / cost windows (workspace `time` crate).
#![cfg_attr(not(feature = "postgres"), allow(dead_code))]

use time::{Date, Duration, Month, OffsetDateTime, PrimitiveDateTime, Time};

/// Today as `YYYY-MM-DD` in UTC.
pub fn utc_today_yyyy_mm_dd() -> String {
    format_date(utc_today())
}

pub fn utc_today() -> Date {
    OffsetDateTime::now_utc().date()
}

pub fn format_date(date: Date) -> String {
    format!(
        "{:04}-{:02}-{:02}",
        date.year(),
        date.month() as u8,
        date.day()
    )
}

pub fn parse_yyyy_mm_dd(day: &str) -> Option<Date> {
    let parts: Vec<_> = day.split('-').collect();
    if parts.len() != 3 {
        return None;
    }
    let year: i32 = parts[0].parse().ok()?;
    let month = Month::try_from(parts[1].parse::<u8>().ok()?).ok()?;
    let day_n: u8 = parts[2].parse().ok()?;
    Date::from_calendar_date(year, month, day_n).ok()
}

pub fn shift_utc_day(day: &str, delta_days: i64) -> Option<String> {
    let date = parse_yyyy_mm_dd(day)?;
    Some(format_date(date + Duration::days(delta_days)))
}

pub fn previous_utc_day(day: &str) -> Option<String> {
    shift_utc_day(day, -1)
}

pub fn month_start_day(day: &str) -> Option<String> {
    let date = parse_yyyy_mm_dd(day)?;
    Some(format_date(
        Date::from_calendar_date(date.year(), date.month(), 1).ok()?,
    ))
}

/// Inclusive UTC day start as unix milliseconds.
pub fn parse_day_start_ms(day: &str) -> Option<i64> {
    let date = parse_yyyy_mm_dd(day)?;
    let dt = PrimitiveDateTime::new(date, Time::MIDNIGHT).assume_utc();
    Some(dt.unix_timestamp() * 1000)
}

/// Inclusive UTC day end as unix milliseconds (last ms of the day).
pub fn parse_day_end_ms(day: &str) -> Option<i64> {
    parse_day_start_ms(day).map(|s| s + 86_400_000 - 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_known_day() {
        let day = "2026-12-13";
        assert_eq!(format_date(parse_yyyy_mm_dd(day).unwrap()), day);
        assert_eq!(shift_utc_day(day, -1).as_deref(), Some("2026-12-12"));
        assert_eq!(month_start_day(day).as_deref(), Some("2026-12-01"));
        let start = parse_day_start_ms(day).unwrap();
        let end = parse_day_end_ms(day).unwrap();
        assert_eq!(end - start, 86_400_000 - 1);
        assert_eq!(start % 1000, 0);
    }
}
