use base64::Engine;
use forge_module_messaging::{
    Decision, MemoryOptoutStore, MemoryPreferenceStore, MessagingPolicy, UnsubscribeSigner,
};
use forge_module_messaging_api::{Channel, MessageCategory, MessageIntent, RecipientKind};
use std::sync::Arc;

#[test]
fn token_roundtrip_and_forgery() {
    let s = UnsubscribeSigner::new([7u8; 32], "https://app.test".into());
    let t = s.sign("default", "u1", Channel::Email);
    assert_eq!(s.verify(&t).unwrap().user_id, "u1");
    let mut forged = t.clone();
    forged.pop();
    assert!(s.verify(&forged).is_err());
    let decoded = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(b"v1.u1.email.deadbeef");
    assert!(s.verify(&decoded).is_err());
}

struct Harness {
    policy: MessagingPolicy,
}

impl Harness {
    fn new(now: u64) -> Self {
        Self {
            policy: MessagingPolicy {
                signer: Some(Arc::new(UnsubscribeSigner::new(
                    [9u8; 32],
                    "https://app.test".into(),
                ))),
                optouts: Arc::new(MemoryOptoutStore::new()),
                preferences: Arc::new(MemoryPreferenceStore::new()),
                now_override: Some(now),
            },
        }
    }

    async fn optout(&self, user_id: &str, channel: Channel) {
        self.policy
            .optouts
            .put(
                "default",
                RecipientKind::Operator,
                user_id,
                channel,
                "unsubscribe",
                unix_now(),
            )
            .await
            .unwrap();
    }

    async fn decide(&self, user_id: &str, channel: Channel, intent: MessageIntent) -> Decision {
        let category = if intent.is_marketing() {
            MessageCategory::Announce
        } else {
            MessageCategory::System
        };
        self.policy
            .policy_check(
                channel,
                "default",
                RecipientKind::Operator,
                user_id,
                "addr@example.com",
                category,
                intent,
                self.policy.clock(),
            )
            .await
            .unwrap()
    }
}

fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn harness() -> Harness {
    Harness::new(unix_now())
}

/// Fixed instant for a Shanghai local hour on 2024-01-01 (UTC+8, no DST).
fn harness_at(shanghai_hour: u32) -> Harness {
    // 2024-01-01 00:00 UTC.
    let utc_midnight = 1_704_067_200u64;
    let now = if shanghai_hour >= 8 {
        utc_midnight + u64::from(shanghai_hour - 8) * 3600
    } else {
        utc_midnight - u64::from(8 - shanghai_hour) * 3600
    };
    Harness::new(now)
}

#[tokio::test]
async fn optout_blocks_marketing_only_and_window_defers() {
    let h = harness();
    h.optout("u1", Channel::Email).await;
    assert!(matches!(
        h.decide("u1", Channel::Email, MessageIntent::Marketing)
            .await,
        Decision::Skip(_)
    ));
    assert!(matches!(
        h.decide("u1", Channel::Email, MessageIntent::Transactional)
            .await,
        Decision::Deliver
    ));
    let h = harness_at(23);
    assert!(matches!(
        h.decide("u1", Channel::Sms, MessageIntent::Marketing).await,
        Decision::Defer(_)
    ));
}
