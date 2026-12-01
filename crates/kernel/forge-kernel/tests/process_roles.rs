use forge_kernel::runtime::{ProcessRole, RuntimeRolePlan};
use std::str::FromStr;

#[test]
fn api_role_starts_only_http() {
    let plan = RuntimeRolePlan::for_role(ProcessRole::Api);
    assert!(plan.http);
    assert!(!plan.workers);
    assert!(!plan.scheduler);
}

#[test]
fn worker_scheduler_role_starts_no_http() {
    let plan = RuntimeRolePlan::for_role(ProcessRole::WorkerScheduler);
    assert!(!plan.http);
    assert!(plan.workers);
    assert!(plan.scheduler);
}

#[test]
fn parses_canonical_role_strings() {
    assert_eq!(ProcessRole::from_str("api").unwrap(), ProcessRole::Api);
    assert_eq!(
        ProcessRole::from_str("api+worker").unwrap(),
        ProcessRole::ApiWorker
    );
    assert_eq!(ProcessRole::from_str("ALL").unwrap(), ProcessRole::All);
    assert!(ProcessRole::from_str("batch").is_err());
}
