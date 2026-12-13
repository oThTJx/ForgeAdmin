//! UTC calendar helpers for AI usage / cost windows (workspace `time` crate).

use time::{Date, Duration, Month, OffsetDateTime, PrimitiveDateTime, Time};

/// Today as `YYYY-MM-DD` in UTC.
pub fn utc_today_yyyy_mm_dd() -> String {
    format_date(utc_today())
}

pub fn utc_today() -> Date {
    OffsetDateTime::now_utc().date()
}

/// Current Unix epoch milliseconds.
pub fn now_unix_ms() -> i64 {
    (OffsetDateTime::now_utc().unix_timestamp_nanos() / 1_000_000) as i64
}

pub fn format_date(date: Date) -> String {
    format!(
        "{:04}-{:02}-{:02}",
        date.year(),
        date.month() as u8,
        date.day()
    )
}

/// RFC 3339 UTC timestamp with millisecond precision.
pub fn format_unix_ms_rfc3339(unix_ms: i64) -> String {
    let ts = OffsetDateTime::from_unix_timestamp_nanos(unix_ms as i128 * 1_000_000)
        .unwrap_or(OffsetDateTime::UNIX_EPOCH);
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}Z",
        ts.year(),
        ts.month() as u8,
        ts.day(),
        ts.hour(),
        ts.minute(),
        ts.second(),
        ts.millisecond()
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
        assert_eq!(shift_utc_day(day, 1).as_deref(), Some("2026-12-14"));
        assert_eq!(month_start_day(day).as_deref(), Some("2026-12-01"));
        let start = parse_day_start_ms(day).unwrap();
        let end = parse_day_end_ms(day).unwrap();
        assert_eq!(end - start, 86_400_000 - 1);
        assert_eq!(start % 1000, 0);
    }

    #[test]
    fn formats_rfc3339_in_utc() {
        assert_eq!(
            format_unix_ms_rfc3339(1_767_225_600_123),
            "2026-01-01T00:00:00.123Z"
        );
        assert_eq!(format_unix_ms_rfc3339(0), "1970-01-01T00:00:00.000Z");
    }
}
