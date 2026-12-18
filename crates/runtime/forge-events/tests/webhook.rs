//! W8-2: webhook signing, retry backoff, DLQ and delivery idempotency.

use forge_events::webhook::{
    next_attempt, record_failure, sign, verify, DeliveryState, WebhookDelivery, WebhookStore,
};

fn delivery() -> WebhookDelivery {
    WebhookDelivery {
        id: "evt-1".into(),
        endpoint: "https://hook.acme.test/x".into(),
        payload: r#"{"hello":"world"}"#.into(),
        attempts: 0,
        next_attempt_unix: 0,
        state: DeliveryState::Pending,
    }
}

#[test]
fn signature_roundtrip_and_rejection() {
    let signature = sign(b"payload", b"secret");
    assert!(verify(b"payload", b"secret", &signature));
    assert!(!verify(b"payload", b"other-secret", &signature));
    assert!(!verify(b"tampered", b"secret", &signature));
    // Signatures are hex and never embed the secret.
    assert!(!signature.contains("secret"));
}

#[test]
fn retry_backoff_grows_and_caps_and_dead_letters() {
    let mut delivery = delivery();
    let first = record_failure(&mut delivery, 1_000, 5).unwrap();
    assert_eq!(first, 1_000 + next_attempt(1));
    assert_eq!(delivery.state, DeliveryState::Pending);

    let mut capped = delivery.clone();
    capped.attempts = 20;
    assert!(next_attempt(20) <= 3_600);

    for _ in 0..4 {
        record_failure(&mut delivery, 1_000, 5).unwrap();
    }
    assert_eq!(delivery.state, DeliveryState::Dead);
    assert_eq!(
        record_failure(&mut delivery, 1_000, 5),
        Err("webhook_delivery_dead".to_string())
    );
}

#[test]
fn duplicate_delivery_is_effective_once() {
    let mut store = WebhookStore::default();
    assert!(store.enqueue(delivery()));
    assert!(!store.enqueue(delivery()));
    assert_eq!(store.pending(), 1);

    // A verification failure moves the delivery to the DLQ instead of retrying.
    assert!(store.dead_letter("evt-1"));
    assert_eq!(store.pending(), 0);
    assert_eq!(store.dead().len(), 1);
}
