//! Task 1 contract: claim identity and delivery budget types.

use forge_jobs::{Claim, ClaimedJob, JobDefinition, JobEnvelope};
use serde_json::json;

#[test]
fn deliveries_defaults_to_zero_when_tenant_present() {
    let envelope: JobEnvelope = serde_json::from_value(json!({
        "id": "job-1",
        "name": "demo.echo",
        "payload": {},
        "attempt": 1,
        "tenant": "global"
    }))
    .expect("envelope");

    assert_eq!(envelope.deliveries, 0);
    assert_eq!(envelope.schedule_id, None);
}

#[test]
fn envelope_without_tenant_fails_closed() {
    let err = serde_json::from_value::<JobEnvelope>(json!({
        "id": "job-1",
        "name": "demo.echo",
        "payload": {},
        "attempt": 1
    }))
    .expect_err("missing tenant");
    assert!(err.to_string().contains("tenant"), "{err}");
}

#[test]
fn max_deliveries_defaults_to_attempts_plus_two() {
    let definition = JobDefinition::new("demo.echo").max_attempts(3);

    assert_eq!(definition.max_deliveries, None);
    assert_eq!(definition.effective_max_deliveries(), 5);
}

#[test]
fn max_deliveries_builder_overrides_default() {
    let definition = JobDefinition::new("demo.echo")
        .max_attempts(3)
        .max_deliveries(7);

    assert_eq!(definition.effective_max_deliveries(), 7);
}

#[test]
fn zero_max_deliveries_is_clamped_to_one() {
    let definition = JobDefinition::new("demo.echo").max_deliveries(0);

    assert_eq!(definition.effective_max_deliveries(), 1);
}

#[test]
fn claim_and_claimed_job_are_send_and_clone() {
    fn assert_send<T: Send + 'static>() {}
    assert_send::<Claim>();
    assert_send::<ClaimedJob>();

    let claim = Claim {
        job_id: "job-1".into(),
        lease_token: "token-1".into(),
    };
    let claimed = ClaimedJob {
        envelope: JobEnvelope::new(forge_jobs::TenantScope::Global, "demo.echo", json!({})),
        claim: claim.clone(),
        deliveries: 1,
    };

    assert_eq!(claimed.clone().claim.lease_token, claim.lease_token);
}
