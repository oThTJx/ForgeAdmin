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
