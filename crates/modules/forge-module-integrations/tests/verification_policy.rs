use forge_module_integrations::verification_policy::{
    MemoryVerificationPolicyStore, MemoryVerificationTestInbox, VerificationPolicy,
    VerificationPolicyStore, VerificationTestInbox,
};
use forge_module_messaging_api::VerificationChannel;

#[tokio::test]
async fn policy_is_channel_scoped_and_normalizes_recipients() {
    let store = MemoryVerificationPolicyStore::new();
    store
        .put(
            VerificationPolicy::try_new(
                VerificationChannel::Email,
                true,
                vec![
                    " Member@Example.COM ".into(),
                    "tester@example.com".into(),
                    "member@example.com".into(),
                ],
            )
            .unwrap(),
        )
        .await
        .unwrap();
    let email = store.get(VerificationChannel::Email).await.unwrap();
    let sms = store.get(VerificationChannel::Sms).await.unwrap();
    assert!(email.test_mode);
    assert_eq!(
        email.test_recipients,
        vec!["member@example.com", "tester@example.com"]
    );
    assert!(!sms.test_mode);
    assert!(sms.test_recipients.is_empty());
}

#[test]
fn invalid_allowlist_entries_are_rejected() {
    assert!(VerificationPolicy::try_new(
        VerificationChannel::Email,
        false,
        vec!["not-an-email".into()],
    )
    .is_err());
}

#[tokio::test]
async fn test_inbox_masks_destination_and_encrypts_code() {
    let inbox = MemoryVerificationTestInbox::with_pepper(b"test-inbox-pepper");
    let id = inbox
        .create(
            "challenge-1",
            VerificationChannel::Email,
            "member@example.com",
            "123456",
            120,
            2_000,
        )
        .await
        .unwrap();
    let listed = inbox.list(1_999).await.unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].destination_masked, "m***@example.com");
    assert_eq!(listed[0].expires_at, 2_120);
    assert_eq!(inbox.reveal(&id, 1_999, "admin-1").await.unwrap(), "123456");
    assert!(!format!("{listed:?}").contains("123456"));
    assert_ne!(inbox.ciphertext_for_test(&id).await.unwrap(), b"123456");
}

#[tokio::test]
async fn expired_test_messages_are_hidden_and_rejected() {
    let inbox = MemoryVerificationTestInbox::with_pepper(b"test-inbox-pepper");
    let id = inbox
        .create(
            "challenge-2",
            VerificationChannel::Sms,
            "+8613900000000",
            "654321",
            300,
            3_000,
        )
        .await
        .unwrap();
    assert!(inbox.list(3_301).await.unwrap().is_empty());
    assert!(inbox.reveal(&id, 3_301, "admin-1").await.is_err());
}

#[tokio::test]
async fn deleting_by_challenge_consumes_test_message() {
    let inbox = MemoryVerificationTestInbox::with_pepper(b"test-inbox-pepper");
    let id = inbox
        .create(
            "challenge-3",
            VerificationChannel::Sms,
            "+8613900000000",
            "111222",
            300,
            4_000,
        )
        .await
        .unwrap();
    inbox.delete_by_challenge("challenge-3").await.unwrap();
    assert!(inbox.reveal(&id, 4_001, "admin-1").await.is_err());
}
