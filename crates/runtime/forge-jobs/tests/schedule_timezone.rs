//! Cron + IANA timezone validation / next-run preview (Task 13).

use forge_jobs::{parse_timezone, CronSchedule, ScheduleSpec};
use serde_json::json;

#[test]
fn invalid_cron_and_timezone_rejected() {
    assert!(CronSchedule::parse("not cron").is_err());
    assert!(parse_timezone("Nope/Zone").is_err());
    let bad = ScheduleSpec {
        id: "s".into(),
        job: "j".into(),
        cron: "0 9 * * *".into(),
        payload: json!({}),
        enabled: true,
        timezone: "Invalid/Zone".into(),
        priority: 0,
        misfire_policy: forge_jobs::MisfirePolicy::CatchUpOnce,
        next_fire_at_unix: None,
        last_fire_at_unix: None,
        last_error: None,
        enqueued_by: None,
    };
    assert!(bad.parse_timezone().is_err());
}

#[test]
fn shanghai_nine_am_is_one_am_utc() {
    // 2024-01-01 00:00 UTC
    const MON_0000: u64 = 1_704_067_200;
    let spec = ScheduleSpec {
        id: "morning".into(),
        job: "demo.echo".into(),
        cron: "0 9 * * *".into(),
        payload: json!({}),
        enabled: true,
        timezone: "Asia/Shanghai".into(),
        priority: 0,
        misfire_policy: forge_jobs::MisfirePolicy::CatchUpOnce,
        next_fire_at_unix: None,
        last_fire_at_unix: None,
        last_error: None,
        enqueued_by: None,
    };
    assert!(!spec.matches_at(MON_0000).unwrap());
    let next = spec.next_after(MON_0000, 24 * 60).unwrap().unwrap();
    // Local 09:00 Asia/Shanghai = 01:00 UTC
    assert_eq!(next, MON_0000 + 3600);
    assert!(spec.matches_at(next).unwrap());
}

#[test]
fn utc_next_run_preview() {
    const MON_0000: u64 = 1_704_067_200;
    let cron = CronSchedule::parse("*/15 * * * *").unwrap();
    assert_eq!(
        cron.next_unix(MON_0000 + 60, 30).unwrap(),
        MON_0000 + 15 * 60
    );
}

#[test]
fn new_york_dst_spring_forward_uses_iana_rules() {
    // 2024-03-10 07:00 UTC is 03:00 in New York after the DST jump.
    const NY_0300: u64 = 1_710_054_000;
    const NY_0330: u64 = 1_710_055_800;
    let missing: ScheduleSpec = ScheduleSpec {
        id: "dst-missing".into(),
        job: "demo.echo".into(),
        cron: "30 2 * * *".into(),
        payload: json!({}),
        enabled: true,
        timezone: "America/New_York".into(),
        priority: 0,
        misfire_policy: forge_jobs::MisfirePolicy::CatchUpOnce,
        next_fire_at_unix: None,
        last_fire_at_unix: None,
        last_error: None,
        enqueued_by: None,
    };
    let present = ScheduleSpec {
        cron: "30 3 * * *".into(),
        ..missing.clone()
    };
    assert!(!missing.matches_at(NY_0300).unwrap());
    assert!(!missing.matches_at(NY_0330).unwrap());
    assert!(present.matches_at(NY_0330).unwrap());
}

#[test]
fn blank_timezone_defaults_to_utc() {
    let utc = parse_timezone("  ").unwrap();
    assert!(CronSchedule::parse("0 9 * * *")
        .unwrap()
        .matches_unix_tz(1_704_099_600, &utc));
}
