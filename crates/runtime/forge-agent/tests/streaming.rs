//! `AgentStreamEvent` has one definition: the `forge-contracts` one.
//!
//! These tests pin the contract wire shape (tag `kind`, `payload` content,
//! `attempt_id` correlation) so a runtime-local redefinition cannot return.

use forge_agent::AgentStreamEvent;
use serde_json::json;

/// `forge_agent::AgentStreamEvent` must be the contract type, not a lookalike.
fn contract_event(event: forge_contracts::agent::AgentStreamEvent) -> AgentStreamEvent {
    event
}

#[test]
fn text_delta_uses_the_contract_kind_tag() {
    let event = AgentStreamEvent::TextDelta {
        attempt_id: "attempt-1".into(),
        text: "Hello".into(),
    };
    let value = serde_json::to_value(&event).unwrap();
    let object = value.as_object().expect("tagged object");

    assert_eq!(
        object.get("kind").and_then(|v| v.as_str()),
        Some("text_delta")
    );
    assert!(
        object.get("type").is_none(),
        "contract tag is `kind`, never `type`: {value}"
    );
    assert_eq!(
        object
            .get("payload")
            .and_then(|payload| payload.get("attempt_id"))
            .and_then(|v| v.as_str()),
        Some("attempt-1")
    );
    assert_eq!(
        serde_json::from_value::<AgentStreamEvent>(value).unwrap(),
        event
    );
}

#[test]
fn round_trip_stays_on_the_contract_type() {
    let event = contract_event(AgentStreamEvent::MessageInterrupted {
        attempt_id: "attempt-1".into(),
    });
    let value = serde_json::to_value(&event).unwrap();
    assert_eq!(
        value,
        json!({
            "kind": "message_interrupted",
            "payload": { "attempt_id": "attempt-1" },
        })
    );
}
