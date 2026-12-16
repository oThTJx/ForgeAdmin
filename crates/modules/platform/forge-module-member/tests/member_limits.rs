//! Member session and profile lifecycle.

use forge_module_member::{MemoryMemberStore};
use std::time::Duration;

#[tokio::test]
async fn logout_invalidates_session() {
    let store = MemoryMemberStore::new();
    let member = store
        .create_with_identity(None, "p", "default")
        .await
        .unwrap();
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
    let member = store
        .create_with_identity(None, "old", "default")
        .await
        .unwrap();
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

use forge_module_member::*;
