//! Category × channel preferences beside compliance opt-out (Task 1b).

use forge_module_messaging::{
    Decision, MemoryOptoutStore, MemoryPreferenceStore, MessagingPolicy, PreferenceStore,
    UnsubscribeSigner,
};
use forge_module_messaging_api::{
    Channel, MessageCategory, MessageIntent, PreferenceState, Recipient, RecipientKind,
};
use std::sync::Arc;

fn policy_with(prefs: Arc<dyn PreferenceStore>) -> MessagingPolicy {
    MessagingPolicy::new(
        Some(Arc::new(UnsubscribeSigner::new(
            [1u8; 32],
            "https://app.test".into(),
        ))),
        Arc::new(MemoryOptoutStore::new()),
    )
    .with_preferences(prefs)
}

#[tokio::test]
async fn preference_deny_blocks_announce_in_app_but_optout_still_marketing_only() {
    let prefs = Arc::new(MemoryPreferenceStore::new());
    let member = Recipient::member("shared");
    prefs
        .set(
            &member,
            MessageCategory::Announce,
            Channel::InApp,
            PreferenceState::Denied,
            1,
        )
        .await
        .unwrap();

    let policy = policy_with(prefs.clone());
    let denied = policy
        .policy_check(
            Channel::InApp,
            "default",
            RecipientKind::Member,
            "shared",
            "",
            MessageCategory::Announce,
            MessageIntent::Marketing,
            10,
        )
        .await
        .unwrap();
    assert!(matches!(denied, Decision::Skip(reason) if reason == "preference_denied"));

    // Opt-out still only applies to marketing channels — transactional in_app is fine.
    let allowed = policy
        .policy_check(
            Channel::InApp,
            "default",
            RecipientKind::Member,
            "shared",
            "",
            MessageCategory::Ops,
            MessageIntent::Transactional,
            10,
        )
        .await
        .unwrap();
    assert_eq!(allowed, Decision::Deliver);

    // Without an opt-out, marketing email is still Deliver (preference was in_app only).
    let email = policy
        .policy_check(
            Channel::Email,
            "default",
            RecipientKind::Member,
            "shared",
            "a@b.c",
            MessageCategory::Announce,
            MessageIntent::Marketing,
            10,
        )
        .await
        .unwrap();
    assert_eq!(email, Decision::Deliver);
}

#[tokio::test]
async fn security_or_system_deny_is_rejected() {
    let prefs = MemoryPreferenceStore::new();
    let op = Recipient::operator("u1");
    let err = prefs
        .set(
            &op,
            MessageCategory::Security,
            Channel::InApp,
            PreferenceState::Denied,
            1,
        )
        .await
        .unwrap_err();
    assert!(err.contains("security/system"));
    let err = prefs
        .set(
            &op,
            MessageCategory::System,
            Channel::Email,
            PreferenceState::Denied,
            1,
        )
        .await
        .unwrap_err();
    assert!(err.contains("security/system"));
}

#[tokio::test]
async fn preference_is_scoped_by_recipient_kind() {
    let prefs = Arc::new(MemoryPreferenceStore::new());
    prefs
        .set(
            &Recipient::operator("shared"),
            MessageCategory::Announce,
            Channel::InApp,
            PreferenceState::Denied,
            1,
        )
        .await
        .unwrap();
    let policy = policy_with(prefs);

    let op = policy
        .policy_check(
            Channel::InApp,
            "default",
            RecipientKind::Operator,
            "shared",
            "",
            MessageCategory::Announce,
            MessageIntent::Marketing,
            10,
        )
        .await
        .unwrap();
    assert!(matches!(op, Decision::Skip(_)));

    let mb = policy
        .policy_check(
            Channel::InApp,
            "default",
            RecipientKind::Member,
            "shared",
            "",
            MessageCategory::Announce,
            MessageIntent::Marketing,
            10,
        )
        .await
        .unwrap();
    assert_eq!(mb, Decision::Deliver);
}
