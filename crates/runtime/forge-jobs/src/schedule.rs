//! Minimal 5-field cron scheduling (minute hour dom month dow), UTC.
//!
//! Supports `*`, numbers, ranges `a-b`, lists `a,b`, and steps `*/n` / `a-b/n`.
//! Day-of-week uses 0/7 = Sunday. Standard "restricted dom OR dow" rule applies.

use crate::error::{JobError, JobResult};
use serde::{Deserialize, Serialize};
use serde_json::Value;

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
}

fn default_true() -> bool {
    true
}

impl ScheduleSpec {
    pub fn parse(&self) -> JobResult<CronSchedule> {
        CronSchedule::parse(&self.cron)
            .map_err(|e| JobError::Message(format!("schedule {}: {e}", self.id)))
    }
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

    /// Whether this schedule fires at the given Unix second (UTC, minute granularity).
    pub fn matches_unix(&self, unix: u64) -> bool {
        let days = (unix / 86_400) as i64;
        let sod = unix % 86_400;
        let hour = (sod / 3_600) as u32;
        let minute = ((sod % 3_600) / 60) as u32;
        let (_year, month, day) = civil_from_days(days);
        let dow = (((days + 4) % 7 + 7) % 7) as u32; // 1970-01-01 = Thursday(4)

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

/// Howard Hinnant's civil-from-days (proleptic Gregorian, UTC).
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
