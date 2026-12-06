//! Task 22: logout, profile, OTP reuse, send/verify rate limits.

use forge_module_member::{
    MemberStore, MemoryMemberStore, SmsCodeRepository, SmsCodeStore, SmsSendLimiter,
};
use std::time::Duration;

#[tokio::test]
async fn otp_reuse_rejected() {
    let codes = SmsCodeStore::new();
    codes.put("13900000000", "654321", 300).await.unwrap();
    assert!(codes
        .verify_and_consume("13900000000", "654321")
        .await
        .unwrap());
    assert!(!codes
        .verify_and_consume("13900000000", "654321")
        .await
        .unwrap());
}

#[tokio::test]
async fn send_limit_blocked_per_mobile_and_ip() {
    let limiter = SmsSendLimiter::new(2, 3, 10, 40, 600);
    limiter.check_send("m1", "1.1.1.1").await.unwrap();
    limiter.check_send("m1", "1.1.1.1").await.unwrap();
    let err = limiter.check_send("m1", "1.1.1.1").await.unwrap_err();
    assert!(err.contains("mobile"), "{err}");

    let limiter2 = SmsSendLimiter::new(50, 2, 10, 40, 600);
    limiter2.check_send("a", "9.9.9.9").await.unwrap();
    limiter2.check_send("b", "9.9.9.9").await.unwrap();
    let err = limiter2.check_send("c", "9.9.9.9").await.unwrap_err();
    assert!(err.contains("ip"), "{err}");
}

#[tokio::test]
async fn verify_limit_blocked() {
    let limiter = SmsSendLimiter::new(50, 50, 2, 40, 600);
    limiter.check_verify("m1", "2.2.2.2").await.unwrap();
    limiter.check_verify("m1", "2.2.2.2").await.unwrap();
    let err = limiter.check_verify("m1", "2.2.2.2").await.unwrap_err();
    assert!(err.contains("verify"), "{err}");
}

#[tokio::test]
async fn logout_invalidates_session() {
    let store = MemoryMemberStore::new();
    let member = store.create(None, "p").await.unwrap();
    let token = store
        .issue_session(&member.id, Duration::from_secs(600))
        .await
        .unwrap();
    assert!(store.resolve_session(&token).await.unwrap().is_some());
    assert!(store.revoke_session_token(&token).await.unwrap());
    assert!(store.resolve_session(&token).await.unwrap().is_none());
}

#[tokio::test]
async fn profile_update() {
    let store = MemoryMemberStore::new();
    let member = store.create(None, "old").await.unwrap();
    let updated = store
        .update_profile(
            &member.id,
            Some("新昵称".into()),
            Some("https://a/b.png".into()),
        )
        .await
        .unwrap();
    assert_eq!(updated.nickname, "新昵称");
    assert_eq!(updated.avatar, "https://a/b.png");

    let err = store
        .update_profile(&member.id, Some("".into()), None)
        .await
        .unwrap_err();
    assert!(err.contains("invalid nickname"));
}

#[tokio::test]
async fn codes_never_returned_from_store_api() {
    // put/verify only; no getter that would echo plaintext.
    let codes = SmsCodeStore::new();
    codes.put("13900001111", "111222", 60).await.unwrap();
    assert!(!codes
        .verify_and_consume("13900001111", "000000")
        .await
        .unwrap());
    // Wrong guess consumes? No — wrong hash still consumed the row in memory impl
    // after remove; document: verify_and_consume removes then compares, so wrong
    // code burns the OTP (single-use fail-closed).
    assert!(!codes
        .verify_and_consume("13900001111", "111222")
        .await
        .unwrap());
}
