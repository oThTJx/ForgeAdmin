use forge_jobs::{
    enqueue_requested_event, parse_enqueue_request, JobEnqueueRequest, TOPIC_JOB_ENQUEUE_REQUESTED,
};
use serde_json::json;

#[test]
fn encode_requires_unique_key() {
    let err = enqueue_requested_event(JobEnqueueRequest {
        tenant: forge_jobs::TenantScope::Global,
        name: "payment.reconcile".into(),
        payload: json!({}),
        unique_key: "  ".into(),
        priority: 0,
        available_at_ms: None,
        actor: None,
        trace_context: None,
        schedule_id: None,
        enqueue_id: None,
    })
    .expect_err("blank unique_key");
    assert!(err.to_string().contains("unique_key"));
}

#[test]
fn encode_requires_name() {
    let err = enqueue_requested_event(JobEnqueueRequest {
        tenant: forge_jobs::TenantScope::Global,
        name: "".into(),
        payload: json!({}),
        unique_key: "k1".into(),
        priority: 0,
        available_at_ms: None,
        actor: None,
        trace_context: None,
        schedule_id: None,
        enqueue_id: None,
    })
    .expect_err("blank name");
    assert!(err.to_string().contains("name"));
}

#[test]
fn round_trip_preserves_fields() {
    let event = enqueue_requested_event(JobEnqueueRequest {
        tenant: forge_jobs::TenantScope::Tenant(
            forge_kernel::core::TenantId::new("acme").expect("tenant"),
        ),
        name: "payment.settled".into(),
        payload: json!({"attempt_id": "a1"}),
        unique_key: "payment.settled:e1".into(),
        priority: 5,
        available_at_ms: Some(1_700_000_000_000),
        actor: None,
        trace_context: None,
        schedule_id: Some("sched-1".into()),
        enqueue_id: Some("enq-1".into()),
    })
    .unwrap();
    assert_eq!(event.name, TOPIC_JOB_ENQUEUE_REQUESTED);
    assert_eq!(event.version, 1);
    let req = parse_enqueue_request(&event).unwrap();
    let (envelope, options) = req.into_enqueue();
    assert_eq!(envelope.name, "payment.settled");
    assert_eq!(envelope.payload["attempt_id"], "a1");
    assert_eq!(options.unique_key.as_deref(), Some("payment.settled:e1"));
    assert_eq!(options.priority.0, 5);
    assert_eq!(options.available_at_ms, Some(1_700_000_000_000));
    assert_eq!(envelope.schedule_id.as_deref(), Some("sched-1"));
    assert_eq!(envelope.enqueue_id.as_deref(), Some("enq-1"));
    // The event envelope is the tenant authority; the request carries it into
    // the queued job unchanged.
    assert_eq!(
        envelope.tenant,
        forge_jobs::TenantScope::Tenant(forge_kernel::core::TenantId::new("acme").unwrap())
    );
}

#[test]
fn parse_rejects_wrong_topic() {
    let mut event = enqueue_requested_event(JobEnqueueRequest {
        tenant: forge_jobs::TenantScope::Global,
        name: "demo.echo".into(),
        payload: json!({}),
        unique_key: "demo:1".into(),
        priority: 0,
        available_at_ms: None,
        actor: None,
        trace_context: None,
        schedule_id: None,
        enqueue_id: None,
    })
    .unwrap();
    event.name = "other.topic".into();
    let err = parse_enqueue_request(&event).expect_err("wrong topic");
    assert!(err.to_string().contains("job.enqueue_requested"));
}
