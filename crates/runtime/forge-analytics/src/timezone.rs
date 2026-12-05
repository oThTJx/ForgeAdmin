//! Profile timezone day bounds (unix seconds). Asia/Shanghai is fixed UTC+8.

pub const SECS_PER_DAY: i64 = 86_400;

/// Offset east of UTC in seconds for a small allowlist of profile timezones.
pub fn timezone_offset_secs(timezone: &str) -> Result<i32, String> {
    match timezone {
        "UTC" | "Etc/UTC" | "Z" => Ok(0),
        "Asia/Shanghai" | "Asia/Hong_Kong" | "Asia/Taipei" => Ok(8 * 3600),
        other => Err(format!("unsupported profile timezone `{other}`")),
    }
}

/// Half-open `[start, end)` unix bounds for the civil day containing `now_unix`
/// in the given timezone offset.
pub fn day_bounds_unix(now_unix: i64, tz_offset_secs: i32) -> (i64, i64) {
    let local = now_unix + i64::from(tz_offset_secs);
    let day_start_local = local - local.rem_euclid(SECS_PER_DAY);
    let day_start = day_start_local - i64::from(tz_offset_secs);
    (day_start, day_start + SECS_PER_DAY)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shanghai_and_utc_disagree_near_midnight_utc() {
        // 2024-01-01 01:00 UTC == 09:00 Shanghai — same civil day both.
        let noonish = 1_704_074_400_i64; // approx
        let sh = timezone_offset_secs("Asia/Shanghai").unwrap();
        let (a0, a1) = day_bounds_unix(noonish, sh);
        let (b0, b1) = day_bounds_unix(noonish, 0);
        assert!(a1 - a0 == SECS_PER_DAY);
        assert!(b1 - b0 == SECS_PER_DAY);
        // Offsets differ so bounds differ unless we picked a lucky second.
        assert_ne!(a0, b0);
    }
}
