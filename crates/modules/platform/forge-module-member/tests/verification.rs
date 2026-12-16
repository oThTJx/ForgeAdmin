use forge_module_member::verification::{
    ChallengeVerification, MemoryVerificationChallengeStore, MemoryVerificationRateLimitStore,
    OsVerificationCodeGenerator, VerificationChallengeStore, VerificationChannel,
    VerificationCodeGenerator, VerificationDestination, VerificationRateLimitStore,
    VerificationSecret,
};
use forge_module_member::{verification_service::VerificationService, MemoryMemberStore};
use forge_module_messaging_api::{
    MessageLocale, VerificationDelivery, VerificationDeliveryMode, VerificationDeliveryReceipt,
    VerificationFuture, VerificationRequest,
};
use std::sync::{Arc, Mutex};

#[test]
fn normalizes_email_and_sms_destinations() {
    let email =
        VerificationDestination::parse(VerificationChannel::Email, " Member@Example.COM ").unwrap();
    assert_eq!(email.normalized(), "member@example.com");

    let mobile =
        VerificationDestination::parse(VerificationChannel::Sms, " +86 139-0000-0000 ").unwrap();
    assert_eq!(mobile.normalized(), "+8613900000000");
}

#[test]
fn generated_codes_are_six_ascii_digits() {
    let generator = OsVerificationCodeGenerator;
    for _ in 0..64 {
        let code = generator.generate().unwrap();
        assert_eq!(code.len(), 6);
        assert!(code.chars().all(|character| character.is_ascii_digit()));
    }
}

#[test]
fn code_and_destination_digests_depend_on_pepper() {
    let left = VerificationSecret::new(b"pepper-a");
    let right = VerificationSecret::new(b"pepper-b");
    let destination =
        VerificationDestination::parse(VerificationChannel::Sms, "+8613900000000").unwrap();
    assert_ne!(
        left.destination_key("default", &destination),
        right.destination_key("default", &destination)
    );
    assert_ne!(
        left.code_hash("default", &destination, "123456"),
        right.code_hash("default", &destination, "123456")
    );
    assert_eq!(left.scope_key("send:sms:+8613900000000").len(), 64);
    assert_ne!(
        left.scope_key("send:sms:+8613900000000"),
        "send:sms:+8613900000000"
    );
}

#[test]
fn verification_secret_debug_does_not_expose_hmac_key() {
    let secret = VerificationSecret::new(b"super-secret-pepper");
    let debug = format!("{secret:?}");
    assert!(!debug.contains("super-secret-pepper"));
    assert!(debug.contains("redacted"));
}

#[tokio::test]
async fn wrong_code_uses_one_attempt_and_fifth_deletes_challenge() {
    let secret = VerificationSecret::new(b"verification-test-pepper");
    let destination =
        VerificationDestination::parse(VerificationChannel::Sms, "+8613900000000").unwrap();
    let key = secret.destination_key("default", &destination);
    let correct = secret.code_hash("default", &destination, "123456");
    let wrong = secret.code_hash("default", &destination, "000000");
    let store = MemoryVerificationChallengeStore::new();
    store
        .issue(
            VerificationChannel::Sms,
            key.clone(),
            correct,
            forge_module_messaging_api::VerificationDeliveryMode::Test,
            1_000,
        )
        .await
        .unwrap();

    for attempt in 1..=4 {
        assert!(matches!(
            store
                .verify_and_consume(VerificationChannel::Sms, &key, &wrong, 1_001)
                .await
                .unwrap(),
            ChallengeVerification::Invalid { remaining_attempts }
                if remaining_attempts == 5 - attempt
        ));
    }
    assert_eq!(
        store
            .verify_and_consume(VerificationChannel::Sms, &key, &wrong, 1_002)
            .await
            .unwrap(),
        ChallengeVerification::NotFound
    );
}

#[tokio::test]
async fn successful_verification_is_single_use() {
    let secret = VerificationSecret::new(b"verification-test-pepper");
    let destination =
        VerificationDestination::parse(VerificationChannel::Email, "member@example.com").unwrap();
    let key = secret.destination_key("default", &destination);
    let hash = secret.code_hash("default", &destination, "123456");
    let store = std::sync::Arc::new(MemoryVerificationChallengeStore::new());
    store
        .issue(
            VerificationChannel::Email,
            key.clone(),
            hash.clone(),
            forge_module_messaging_api::VerificationDeliveryMode::Live,
            2_000,
        )
        .await
        .unwrap();

    let first = store.clone();
    let second = store.clone();
    let key_a = key.clone();
    let key_b = key.clone();
    let hash_a = hash.clone();
    let hash_b = hash.clone();
    let (left, right) = tokio::join!(
        async move {
            first
                .verify_and_consume(VerificationChannel::Email, &key_a, &hash_a, 2_001)
                .await
                .unwrap()
        },
        async move {
            second
                .verify_and_consume(VerificationChannel::Email, &key_b, &hash_b, 2_001)
                .await
                .unwrap()
        }
    );
    let verified = [left, right]
        .into_iter()
        .filter(|result| matches!(result, ChallengeVerification::Verified { .. }))
        .count();
    assert_eq!(verified, 1);
}

#[tokio::test]
async fn issue_rejects_a_second_send_inside_cooldown() {
    let store = MemoryVerificationChallengeStore::new();
    let channel = VerificationChannel::Sms;
    let key = "destination-key".to_string();
    store
        .issue(
            channel,
            key.clone(),
            "hash-a".into(),
            forge_module_messaging_api::VerificationDeliveryMode::Test,
            3_000,
        )
        .await
        .unwrap();
    let error = store
        .issue(
            channel,
            key,
            "hash-b".into(),
            forge_module_messaging_api::VerificationDeliveryMode::Test,
            3_030,
        )
        .await
        .unwrap_err();
    assert!(error.to_string().contains("too soon"));
}

#[tokio::test]
async fn rate_limit_store_enforces_shared_key_window() {
    let store = MemoryVerificationRateLimitStore::new();
    store.hit("send:sms:member", 2, 600, 4_000).await.unwrap();
    store.hit("send:sms:member", 2, 600, 4_001).await.unwrap();
    let error = store
        .hit("send:sms:member", 2, 600, 4_002)
        .await
        .unwrap_err();
    assert!(error.to_string().contains("rate limited"));
    store.hit("send:sms:member", 2, 600, 4_601).await.unwrap();
}

struct CapturingDelivery {
    channel: VerificationChannel,
    locale: Mutex<Option<MessageLocale>>,
}

impl VerificationDelivery for CapturingDelivery {
    fn channel(&self) -> VerificationChannel {
        self.channel
    }

    fn send<'a>(
        &'a self,
        request: &'a VerificationRequest,
    ) -> VerificationFuture<'a, VerificationDeliveryReceipt> {
        *self.locale.lock().unwrap() = Some(request.locale);
        Box::pin(async {
            Ok(VerificationDeliveryReceipt {
                mode: VerificationDeliveryMode::Live,
                provider_request_id: Some("cap-1".into()),
            })
        })
    }
}

#[tokio::test]
async fn member_forwards_locale() {
    let email = Arc::new(CapturingDelivery {
        channel: VerificationChannel::Email,
        locale: Mutex::new(None),
    });
    let sms = Arc::new(CapturingDelivery {
        channel: VerificationChannel::Sms,
        locale: Mutex::new(None),
    });
    let service = VerificationService::new(
        VerificationSecret::new(b"locale-test-pepper"),
        Arc::new(MemoryVerificationChallengeStore::new()),
        Arc::new(MemoryVerificationRateLimitStore::new()),
        email.clone(),
        sms,
        Arc::new(MemoryMemberStore::new()),
    )
    .with_generator(Arc::new(OsVerificationCodeGenerator));
    service
        .send(
            VerificationChannel::Email,
            "member@example.com",
            "127.0.0.1",
            MessageLocale::En,
            "default",
        )
        .await
        .unwrap();
    assert_eq!(*email.locale.lock().unwrap(), Some(MessageLocale::En));
}
