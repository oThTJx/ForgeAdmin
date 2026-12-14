//! Minimal 5-field cron scheduling (minute hour dom month dow) with IANA timezones.
//!
//! Supports `*`, numbers, ranges `a-b`, lists `a,b`, and steps `*/n` / `a-b/n`.
//! Day-of-week uses 0/7 = Sunday. Standard "restricted dom OR dow" rule applies.
//! Schedule fields are evaluated in [`ScheduleSpec::timezone`] (default `UTC`).

use crate::error::{JobError, JobResult};
use crate::JobActor;
use jiff::{tz::TimeZone, Timestamp};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Save/preview horizon: long enough to contain a Gregorian leap-day fire.
pub const NEXT_FIRE_HORIZON_DAYS: u64 = 8 * 366;

/// A scheduled job definition. `cron` is validated by [`ScheduleSpec::parse`].
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScheduleSpec {
    pub id: String,
    pub job: String,
    pub cron: String,
    #[serde(default)]
    pub payload: Value,
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// IANA timezone name (e.g. `Asia/Shanghai`). Defaults to `UTC`.
    #[serde(default = "default_timezone")]
    pub timezone: String,
    /// Enqueue priority for jobs produced by this schedule.
    #[serde(default)]
    pub priority: i32,
    /// How missed fires are handled after downtime.
    #[serde(default)]
    pub misfire_policy: MisfirePolicy,
    /// Server-owned next due time (Unix seconds).
    #[serde(default)]
    pub next_fire_at_unix: Option<u64>,
    /// Server-owned last successful fire (Unix seconds).
    #[serde(default)]
    pub last_fire_at_unix: Option<u64>,
    /// Server-owned last scheduler error.
    #[serde(default)]
    pub last_error: Option<String>,
    /// Principal recorded when the schedule was saved; fired jobs run under it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enqueued_by: Option<JobActor>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum MisfirePolicy {
    #[default]
    CatchUpOnce,
    Skip,
}

fn default_true() -> bool {
    true
}

fn default_timezone() -> String {
    "UTC".into()
}

impl ScheduleSpec {
    pub fn parse(&self) -> JobResult<CronSchedule> {
        CronSchedule::parse(&self.cron)
            .map_err(|e| JobError::Message(format!("schedule {}: {e}", self.id)))
    }

    pub fn parse_timezone(&self) -> Result<TimeZone, String> {
        parse_timezone(&self.timezone)
    }

    /// Whether this schedule fires at `unix` (UTC seconds) in its timezone.
    pub fn matches_at(&self, unix: u64) -> Result<bool, String> {
        let cron = CronSchedule::parse(&self.cron)?;
        let tz = parse_timezone(&self.timezone)?;
        Ok(cron.matches_unix_tz(unix, &tz))
    }

    /// Next fire at or after `unix` (UTC seconds), searching up to `max_minutes`.
    pub fn next_after(&self, unix: u64, max_minutes: u64) -> Result<Option<u64>, String> {
        let cron = CronSchedule::parse(&self.cron)?;
        let tz = parse_timezone(&self.timezone)?;
        Ok(cron.next_unix_tz(unix, &tz, max_minutes))
    }

    /// Next occurrence from `now + 60`, searching the save/preview horizon.
    pub fn next_occurrence(&self, now: u64) -> Result<Option<u64>, String> {
        self.next_after(
            now.saturating_add(60),
            NEXT_FIRE_HORIZON_DAYS.saturating_mul(24 * 60),
        )
    }
}

pub fn parse_timezone(name: &str) -> Result<TimeZone, String> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Ok(TimeZone::UTC);
    }
    TimeZone::get(trimmed).map_err(|_| format!("unknown IANA timezone '{trimmed}'"))
}

#[derive(Debug, Clone)]
pub struct CronSchedule {
    minutes: u64,
    hours: u64,
    dom: u64,
    months: u64,
    dow: u64,
    dom_restricted: bool,
    dow_restricted: bool,
}

impl CronSchedule {
    pub fn parse(expr: &str) -> Result<Self, String> {
        let fields: Vec<&str> = expr.split_whitespace().collect();
        if fields.len() != 5 {
            return Err(format!("expected 5 cron fields, got {}", fields.len()));
        }
        Ok(Self {
            minutes: parse_field(fields[0], 0, 59, None)?,
            hours: parse_field(fields[1], 0, 23, None)?,
            dom: parse_field(fields[2], 1, 31, None)?,
            months: parse_field(fields[3], 1, 12, None)?,
            dow: parse_field(fields[4], 0, 7, Some(0))?,
            dom_restricted: fields[2].trim() != "*",
            dow_restricted: fields[4].trim() != "*",
        })
    }

    /// Whether this schedule fires at the given Unix second (UTC civil time).
    pub fn matches_unix(&self, unix: u64) -> bool {
        self.matches_unix_tz(unix, &TimeZone::UTC)
    }

    pub fn matches_unix_tz(&self, unix: u64, tz: &TimeZone) -> bool {
        let Ok(second) = i64::try_from(unix) else {
            return false;
        };
        let Ok(timestamp) = Timestamp::from_second(second) else {
            return false;
        };
        let dt = tz.to_datetime(timestamp);
        let minute = dt.minute() as u32;
        let hour = dt.hour() as u32;
        let day = dt.day() as u32;
        let month = dt.month() as u32;
        let dow = dt.weekday().to_sunday_zero_offset() as u32;

        if !has(self.months, month) || !has(self.minutes, minute) || !has(self.hours, hour) {
            return false;
        }
        let dom_ok = has(self.dom, day);
        let dow_ok = has(self.dow, dow);
        if self.dom_restricted && self.dow_restricted {
            dom_ok || dow_ok
        } else {
            dom_ok && dow_ok
        }
    }

    /// Next matching minute at or after `unix`, searching at most `max_minutes` ahead.
    pub fn next_unix(&self, unix: u64, max_minutes: u64) -> Option<u64> {
        self.next_unix_tz(unix, &TimeZone::UTC, max_minutes)
    }

    pub fn next_unix_tz(&self, unix: u64, tz: &TimeZone, max_minutes: u64) -> Option<u64> {
        let start = unix - (unix % 60);
        for i in 0..=max_minutes {
            let candidate = start.saturating_add(i.saturating_mul(60));
            if self.matches_unix_tz(candidate, tz) {
                return Some(candidate);
            }
        }
        None
    }
}

fn has(bits: u64, value: u32) -> bool {
    value < 64 && bits & (1u64 << value) != 0
}

/// Parse one cron field into a bit set. `wrap` maps an out-of-range alias
/// (e.g. dow 7 → 0) onto its canonical value.
fn parse_field(spec: &str, min: u32, max: u32, wrap: Option<u32>) -> Result<u64, String> {
    let mut bits = 0u64;
    for part in spec.split(',') {
        let part = part.trim();
        if part.is_empty() {
            return Err(format!("empty cron field item in '{spec}'"));
        }
        let (range, step) = match part.split_once('/') {
            Some((r, s)) => (
                r,
                s.parse::<u32>()
                    .map_err(|_| format!("invalid step '{s}'"))?,
            ),
            None => (part, 1),
        };
        if step == 0 {
            return Err("cron step must be > 0".into());
        }
        let (lo, hi) = if range == "*" {
            (min, max)
        } else if let Some((a, b)) = range.split_once('-') {
            (
                a.parse::<u32>()
                    .map_err(|_| format!("invalid range start '{a}'"))?,
                b.parse::<u32>()
                    .map_err(|_| format!("invalid range end '{b}'"))?,
            )
        } else {
            let v = range
                .parse::<u32>()
                .map_err(|_| format!("invalid value '{range}'"))?;
            (v, v)
        };
        if lo < min || hi > max || lo > hi {
            return Err(format!("cron value out of range in '{part}'"));
        }
        let mut v = lo;
        while v <= hi {
            let canonical = match wrap {
                Some(zero) if v == max && zero == 0 => 0,
                _ => v,
            };
            bits |= 1u64 << canonical;
            v += step;
        }
    }
    Ok(bits)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    // 2024-01-01T00:00:00Z (Monday) and +9h.
    const MON_0000: u64 = 1_704_067_200;
    const MON_0900: u64 = 1_704_099_600;

    #[test]
    fn every_minute_matches() {
        let c = CronSchedule::parse("* * * * *").unwrap();
        assert!(c.matches_unix(MON_0000));
        assert!(c.matches_unix(MON_0000 + 61));
    }

    #[test]
    fn step_minutes() {
        let c = CronSchedule::parse("*/15 * * * *").unwrap();
        assert!(c.matches_unix(MON_0000)); // minute 0
        assert!(c.matches_unix(MON_0000 + 15 * 60));
        assert!(!c.matches_unix(MON_0000 + 5 * 60));
    }

    #[test]
    fn weekday_range() {
        let c = CronSchedule::parse("0 9 * * 1-5").unwrap();
        assert!(c.matches_unix(MON_0900)); // Monday
        assert!(c.matches_unix(MON_0900 + 86_400)); // Tuesday, still in 1-5
                                                    // Sunday 09:00 (6 days later) must not match.
        assert!(!c.matches_unix(MON_0900 + 6 * 86_400));
    }

    #[test]
    fn day_of_month() {
        let c = CronSchedule::parse("0 0 1 * *").unwrap();
        assert!(c.matches_unix(MON_0000)); // Jan 1
        assert!(!c.matches_unix(MON_0000 + 86_400)); // Jan 2
    }

    #[test]
    fn sunday_alias_seven() {
        let sun7 = CronSchedule::parse("0 9 * * 7").unwrap();
        let sun0 = CronSchedule::parse("0 9 * * 0").unwrap();
        let sunday = MON_0900 + 6 * 86_400;
        assert!(sun7.matches_unix(sunday));
        assert!(sun0.matches_unix(sunday));
    }

    #[test]
    fn rejects_bad_expressions() {
        assert!(CronSchedule::parse("* * * *").is_err());
        assert!(CronSchedule::parse("60 * * * *").is_err());
        assert!(CronSchedule::parse("*/0 * * * *").is_err());
    }

    #[test]
    fn timezone_shifts_local_hour() {
        // 2024-01-01 00:00 UTC = 08:00 Asia/Shanghai
        let c = CronSchedule::parse("0 8 * * *").unwrap();
        assert!(c.matches_unix_tz(MON_0000, &parse_timezone("Asia/Shanghai").unwrap()));
        assert!(!c.matches_unix(MON_0000));
    }

    #[test]
    fn next_after_finds_next_hour() {
        let c = CronSchedule::parse("0 * * * *").unwrap();
        let next = c.next_unix(MON_0000 + 60, 120).unwrap();
        assert_eq!(next, MON_0000 + 3600);
    }

    #[test]
    fn unknown_timezone_rejected() {
        assert!(parse_timezone("Not/AZone").is_err());
        assert_eq!(parse_timezone("UTC").unwrap(), TimeZone::UTC);
    }

    #[test]
    fn schedule_spec_next_after_with_tz() {
        let spec = ScheduleSpec {
            id: "s1".into(),
            job: "demo.echo".into(),
            cron: "0 9 * * *".into(),
            payload: json!({}),
            enabled: true,
            timezone: "Asia/Shanghai".into(),
            priority: 0,
            misfire_policy: MisfirePolicy::CatchUpOnce,
            next_fire_at_unix: None,
            last_fire_at_unix: None,
            last_error: None,
            enqueued_by: None,
        };
        // 00:00 UTC → next local 09:00 Shanghai = 01:00 UTC same day
        let next = spec.next_after(MON_0000, 24 * 60).unwrap().unwrap();
        assert_eq!(next, MON_0000 + 3600);
    }
}
