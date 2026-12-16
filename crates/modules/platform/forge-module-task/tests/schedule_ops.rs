//! Schedule timezone validation helpers used by task admin routes.

use forge_jobs::{parse_timezone, CronSchedule, ScheduleSpec};
use serde_json::json;

#[test]
fn build_schedule_inputs_validate() {
    assert!(CronSchedule::parse("* * * * *").is_ok());
    assert!(parse_timezone("Asia/Shanghai").is_ok());
    assert!(parse_timezone("").is_ok()); // empty → UTC
    assert!(parse_timezone("Not/Real").is_err());

    let spec = ScheduleSpec {
        id: "s1".into(),
        job: "demo.echo".into(),
        cron: "0 9 * * 1-5".into(),
        payload: json!({}),
        enabled: true,
        timezone: "UTC".into(),
        priority: 0,
        misfire_policy: forge_jobs::MisfirePolicy::CatchUpOnce,
        next_fire_at_unix: None,
        last_fire_at_unix: None,
        last_error: None,
        enqueued_by: None,
    };
    assert!(spec.next_after(1_704_067_200, 10_080).unwrap().is_some());
}
