//! Task 21: admin lifecycle — disable blocks login paths; revoke invalidates sessions.

use forge_module_member::{assert_member_active, MemberStore, MemoryMemberStore, SmsCodeStore};
use forge_web::WebError;
use std::time::Duration;

#[tokio::test]
async fn disable_blocks_all_login_paths() {
    let store = MemoryMemberStore::new();
    let member = store
        .create(Some("13800000000".into()), "u1")
        .await
        .unwrap();
    store
        .bind_social(&member.id, "wechat_mnp", "oid-1", None)
        .await
        .unwrap();
    store
        .bind_social(&member.id, "oauth_github", "oid-gh", None)
        .await
        .unwrap();

    store.set_status(&member.id, "disabled").await.unwrap();
    let disabled = store.get(&member.id).await.unwrap().unwrap();
    assert!(matches!(
        assert_member_active(&disabled),
        Err(WebError::Forbidden(_))
    ));

    // SMS / WeChat / OAuth all end in issue_session which refuses disabled.
    let err = store
        .issue_session(&member.id, Duration::from_secs(60))
        .await
        .unwrap_err();
    assert!(err.contains("disabled"));

    let via_wx = store
        .find_by_social("wechat_mnp", "oid-1")
        .await
        .unwrap()
        .unwrap();
    assert!(assert_member_active(&via_wx).is_err());
    let via_oauth = store
        .find_by_social("oauth_github", "oid-gh")
        .await
        .unwrap()
        .unwrap();
    assert!(assert_member_active(&via_oauth).is_err());
    let via_mobile = store
        .find_by_mobile("13800000000")
        .await
        .unwrap()
        .unwrap();
    assert!(assert_member_active(&via_mobile).is_err());
}

#[tokio::test]
async fn revoke_invalidates_session() {
    let store = MemoryMemberStore::new();
    let member = store.create(None, "u2").await.unwrap();
    let token = store
        .issue_session(&member.id, Duration::from_secs(3600))
        .await
        .unwrap();
    assert!(store.resolve_session(&token).await.unwrap().is_some());

    let n = store.revoke_sessions(&member.id).await.unwrap();
    assert!(n >= 1);
    assert!(store.resolve_session(&token).await.unwrap().is_none());
}

#[tokio::test]
async fn disable_revokes_and_last_login_stamped() {
    let store = MemoryMemberStore::new();
    let member = store.create(None, "u3").await.unwrap();
    let token = store
        .issue_session(&member.id, Duration::from_secs(3600))
        .await
        .unwrap();
    store.touch_last_login(&member.id).await.unwrap();
    let stamped = store.get(&member.id).await.unwrap().unwrap();
    assert!(stamped.last_login_at.is_some());

    store.set_status(&member.id, "disabled").await.unwrap();
    store.revoke_sessions(&member.id).await.unwrap();
    assert!(store.resolve_session(&token).await.unwrap().is_none());
}

#[tokio::test]
async fn sms_code_single_use() {
    use forge_module_member::SmsCodeRepository;
    let codes = SmsCodeStore::new();
    codes.put("13800000001", "123456", 300).await.unwrap();
    assert!(codes
        .verify_and_consume("13800000001", "123456")
        .await
        .unwrap());
    assert!(!codes
        .verify_and_consume("13800000001", "123456")
        .await
        .unwrap());
}
