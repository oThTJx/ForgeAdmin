//! Cross-tenant isolation for recipient-keyed messaging tables.
//!
//! `messaging_preferences`, `messaging_optouts`, `messaging_campaign_recipients`
//! and `messaging_idempotency` are keyed `(tenant_id, …)`. Two tenants that reuse
//! one recipient id, campaign id or idempotency key must never observe each
//! other's rows (ADR-031 §1).

use forge_kernel::core::TenantId;
use forge_module_messaging::{
    ClaimOutcome, Decision, IdempotencyStore, MemoryIdempotencyStore, MemoryOptoutStore,
    MemoryPreferenceStore, MemoryRecipientSnapshotStore, MessagingPolicy, OptoutStore,
    PreferenceStore, RecipientSnapshotStore,
};
use forge_module_messaging_api::{
    Channel, MessageCategory, MessageIntent, PreferenceState, Recipient, RecipientKind,
};

fn tenant(id: &str) -> TenantId {
    TenantId::new(id).expect("valid test tenant")
}

#[tokio::test]
async fn preferences_of_two_tenants_sharing_a_recipient_id_stay_separate() {
    let prefs = MemoryPreferenceStore::new();
    let in_a = Recipient::member_in("tenant-a", "shared-recipient");
    let in_b = Recipient::member_in("tenant-b", "shared-recipient");

    prefs
        .set(
            &in_a,
            MessageCategory::Announce,
            Channel::InApp,
            PreferenceState::Denied,
            1,
        )
        .await
        .unwrap();
    prefs
        .set(
            &in_b,
            MessageCategory::Announce,
            Channel::InApp,
            PreferenceState::Allowed,
            2,
        )
        .await
        .unwrap();

    assert_eq!(
        prefs
            .get(&in_a, MessageCategory::Announce, Channel::InApp)
            .await
            .unwrap(),
        Some(PreferenceState::Denied)
    );
    assert_eq!(
        prefs
            .get(&in_b, MessageCategory::Announce, Channel::InApp)
            .await
            .unwrap(),
        Some(PreferenceState::Allowed)
    );
    assert!(prefs
        .is_denied(&in_a, MessageCategory::Announce, Channel::InApp)
        .await
        .unwrap());
    assert!(!prefs
        .is_denied(&in_b, MessageCategory::Announce, Channel::InApp)
        .await
        .unwrap());

    // Listing never crosses the tenant boundary.
    let rows_a = prefs.list(&in_a).await.unwrap();
    assert_eq!(rows_a.len(), 1);
    assert_eq!(rows_a[0].tenant_id, "tenant-a");
    let rows_b = prefs.list(&in_b).await.unwrap();
    assert_eq!(rows_b.len(), 1);
    assert_eq!(rows_b[0].tenant_id, "tenant-b");
}

#[tokio::test]
async fn optout_in_one_tenant_does_not_suppress_another() {
    let optouts = MemoryOptoutStore::new();
    optouts
        .put(
            "tenant-a",
            RecipientKind::Member,
            "shared-recipient",
            Channel::InApp,
            "unsubscribe_link",
            1,
        )
        .await
        .unwrap();
    let policy = MessagingPolicy::new(None, std::sync::Arc::new(optouts));

    let suppressed = policy
        .policy_check(
            Channel::InApp,
            "tenant-a",
            RecipientKind::Member,
            "shared-recipient",
            "",
            MessageCategory::Announce,
            MessageIntent::Marketing,
            10,
        )
        .await
        .unwrap();
    assert_eq!(suppressed, Decision::Skip("opted_out".into()));

    let delivered = policy
        .policy_check(
            Channel::InApp,
            "tenant-b",
            RecipientKind::Member,
            "shared-recipient",
            "",
            MessageCategory::Announce,
            MessageIntent::Marketing,
            10,
        )
        .await
        .unwrap();
    assert_eq!(delivered, Decision::Deliver);
}

#[tokio::test]
async fn campaign_recipients_are_tenant_scoped() {
    let store = MemoryRecipientSnapshotStore::new();
    let a = tenant("tenant-a");
    let b = tenant("tenant-b");
    let c = tenant("tenant-c");
    let user_ids = vec!["u1".to_string(), "u2".to_string()];

    assert_eq!(
        store
            .insert_many(&a, "camp-1", RecipientKind::Member, &user_ids)
            .await
            .unwrap(),
        2
    );
    // Same campaign id and same recipient ids under a second tenant must insert
    // independently instead of colliding on a shared primary key.
    assert_eq!(
        store
            .insert_many(&b, "camp-1", RecipientKind::Member, &user_ids)
            .await
            .unwrap(),
        2
    );
    // A replay inside one tenant still dedupes.
    assert_eq!(
        store
            .insert_many(&a, "camp-1", RecipientKind::Member, &user_ids)
            .await
            .unwrap(),
        0
    );

    for owner in [&a, &b] {
        let page = store
            .page_after(owner, "camp-1", RecipientKind::Member, "", 100)
            .await
            .unwrap();
        assert_eq!(page, user_ids);
        assert!(!store
            .is_empty(owner, "camp-1", RecipientKind::Member)
            .await
            .unwrap());
    }

    // A third tenant sees nothing for the very same campaign id.
    assert!(store
        .is_empty(&c, "camp-1", RecipientKind::Member)
        .await
        .unwrap());
    assert!(store
        .page_after(&c, "camp-1", RecipientKind::Member, "", 100)
        .await
        .unwrap()
        .is_empty());
}

#[tokio::test]
async fn idempotency_keys_do_not_replay_across_tenants() {
    let store = MemoryIdempotencyStore::new();
    let a = tenant("tenant-a");
    let b = tenant("tenant-b");

    assert!(matches!(
        store
            .claim(&a, "notify", "shared-key", "hash")
            .await
            .unwrap(),
        ClaimOutcome::New
    ));
    store
        .commit(&a, "notify", "shared-key", "subject-a")
        .await
        .unwrap();
    assert!(matches!(
        store.claim(&a, "notify", "shared-key", "hash").await.unwrap(),
        ClaimOutcome::Replay { subject_id } if subject_id == "subject-a"
    ));

    // The same key under another tenant is a fresh claim, never a replay of A's
    // subject id.
    assert!(matches!(
        store
            .claim(&b, "notify", "shared-key", "hash")
            .await
            .unwrap(),
        ClaimOutcome::New
    ));
    store
        .commit(&b, "notify", "shared-key", "subject-b")
        .await
        .unwrap();
    assert!(matches!(
        store.claim(&b, "notify", "shared-key", "hash").await.unwrap(),
        ClaimOutcome::Replay { subject_id } if subject_id == "subject-b"
    ));
    // Tenant A's replay still resolves to A's own subject.
    assert!(matches!(
        store.claim(&a, "notify", "shared-key", "hash").await.unwrap(),
        ClaimOutcome::Replay { subject_id } if subject_id == "subject-a"
    ));
}
