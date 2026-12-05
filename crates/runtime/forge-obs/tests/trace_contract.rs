//! Capability / HTTP span contract (Plan 4C).

use forge_contracts::obs::TraceContext;
use forge_obs::{CapabilitySpanKind, CapabilityTraceEvent, CapabilityTraceRecorder};

#[test]
fn attempt_carries_traceparent_and_capability_id() {
    let parent =
        TraceContext::from_parts("4bf92f3577b34da6a3ce929d0e0e4736", "00f067aa0ba902b7", true);
    let rec = CapabilityTraceRecorder::new();
    let attempt = rec.begin_attempt(Some(&parent), "demo.query");
    assert!(attempt.traceparent().starts_with("00-"));
    assert!(attempt.traceparent().contains(&parent.trace_id));
    let attrs = attempt.allow();
    assert_eq!(attrs.capability_id, "demo.query");
    assert!(!attrs.traceparent.is_empty());

    let spans = rec.spans();
    assert_eq!(spans.len(), 2);
    assert_eq!(spans[0].kind, CapabilitySpanKind::Attempt);
    assert_eq!(spans[1].kind, CapabilitySpanKind::Handler);
    assert_eq!(spans[0].attrs.capability_id, "demo.query");
    assert_eq!(spans[0].attrs.traceparent, attrs.traceparent);
}

#[test]
fn deny_before_execute_emits_event_without_handler_span() {
    let rec = CapabilityTraceRecorder::new();
    let attempt = rec.begin_attempt(None, "demo.mutate");
    attempt.deny("missing permission");

    let spans = rec.spans();
    assert_eq!(spans.len(), 1);
    assert_eq!(spans[0].kind, CapabilitySpanKind::Attempt);
    assert!(spans.iter().all(|s| s.kind != CapabilitySpanKind::Handler));

    let events = rec.events();
    assert_eq!(events.len(), 1);
    match &events[0] {
        CapabilityTraceEvent::DeniedBeforeExecute {
            capability_id,
            reason,
            traceparent,
        } => {
            assert_eq!(capability_id, "demo.mutate");
            assert_eq!(reason, "missing permission");
            assert!(traceparent.starts_with("00-"));
        }
    }
}

#[test]
fn unsupported_major_is_caller_policy_not_handler() {
    // Contract majors are rejected before invoke; mirror as deny-before-execute.
    let rec = CapabilityTraceRecorder::new();
    rec.begin_attempt(None, "legacy.v0.op")
        .deny("CONTRACT_VERSION unsupported major");
    assert!(rec
        .spans()
        .iter()
        .all(|s| s.kind != CapabilitySpanKind::Handler));
    assert!(matches!(
        &rec.events()[0],
        CapabilityTraceEvent::DeniedBeforeExecute { reason, .. }
            if reason.contains("CONTRACT_VERSION")
    ));
}
