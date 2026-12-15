//! ADR-002 / ADR-007   prove disable + perm_version invalidate sessions.

use forge_auth::{
    AuthError, AuthService, MemorySessionStore, MemoryUserDirectory, SessionStore, UserAccount,
    UserDirectory, UserStatus,
};
use forge_kernel::core::AttrMap;
use std::sync::Arc;
use std::time::Duration;

async fn setup() -> (
    Arc<MemoryUserDirectory>,
    Arc<MemorySessionStore>,
    AuthService<MemoryUserDirectory, MemorySessionStore>,
) {
    let users = Arc::new(MemoryUserDirectory::new());
    let sessions = Arc::new(MemorySessionStore::new());
    let auth = AuthService::new(users.clone(), sessions.clone());
    let password = auth.hash_password("secret").unwrap();
    users
        .upsert(UserAccount {
            id: "u1".into(),
            username: "alice".into(),
            password,
            status: UserStatus::Active,
            permissions: vec!["users:read".into()],
            perm_version: 1,
            deleted: false,
            attrs: AttrMap::new().set("site", "a"),
            allowed_entries: vec!["ops-console".into()],
            locale: "zh-CN".into(),
        
            is_platform_admin: false,})
        .await
        .unwrap();
    (users, sessions, auth)
}

#[tokio::test]
async fn disable_user_rejects_existing_session() {
    let (_users, _sessions, auth) = setup().await;
    let session = auth.login("alice", "secret").await.unwrap();
    assert!(auth.authenticate(&session.session_id).await.is_ok());

    auth.disable_user("u1").await.unwrap();

    let err = auth.authenticate(&session.session_id).await.unwrap_err();
    let msg = err.to_string();
    assert!(
        msg.contains("session missing") || msg.contains("disabled"),
        "unexpected: {msg}"
    );
}

#[tokio::test]
async fn perm_version_bump_rejects_old_session_without_manual_kick() {
    let (_users, sessions, auth) = setup().await;
    let session = auth.login("alice", "secret").await.unwrap();
    assert!(sessions.get(&session.session_id).await.unwrap().is_some());

    auth.set_permissions("u1", vec!["users:write".into()])
        .await
        .unwrap();

    let err = auth.authenticate(&session.session_id).await.unwrap_err();
    assert!(
        err.to_string().contains("permission version stale"),
        "unexpected: {err}"
    );
}

#[tokio::test]
async fn authoritative_status_blocks_even_if_session_not_revoked() {
    let (users, sessions, auth) = setup().await;
    let session = auth.login("alice", "secret").await.unwrap();

    let mut user = users.find_by_id("u1").await.unwrap().unwrap();
    user.status = UserStatus::Disabled;
    users.save(user).await.unwrap();
    assert!(sessions.get(&session.session_id).await.unwrap().is_some());

    let err = auth.authenticate(&session.session_id).await.unwrap_err();
    assert!(err.to_string().contains("disabled"));
}

#[tokio::test]
async fn login_binds_entry_and_copies_attrs() {
    let (_users, _sessions, auth) = setup().await;
    let session = auth
        .login_with_entry("alice", "secret", Some("ops-console"))
        .await
        .unwrap();
    let (_s, _u, identity) = auth.authenticate(&session.session_id).await.unwrap();
    assert_eq!(
        identity.entry.as_ref().map(|e| e.as_str()),
        Some("ops-console")
    );
    assert_eq!(identity.attrs.get("site"), Some("a"));
}

#[tokio::test]
async fn disabled_user_login_is_indistinguishable_from_bad_password() {
    let (users, _sessions, auth) = setup().await;
    let mut user = users.find_by_id("u1").await.unwrap().unwrap();
    user.status = UserStatus::Disabled;
    users.save(user).await.unwrap();

    let disabled = auth.login("alice", "secret").await.unwrap_err();
    let wrong = auth.login("alice", "wrong").await.unwrap_err();
    let missing = auth.login("ghost", "whatever").await.unwrap_err();

    assert!(
        matches!(disabled, AuthError::InvalidCredentials),
        "disabled login leaks account state: {disabled}"
    );
    assert!(matches!(wrong, AuthError::InvalidCredentials));
    assert!(matches!(missing, AuthError::InvalidCredentials));
}

#[tokio::test]
async fn expired_session_is_rejected() {
    let users = Arc::new(MemoryUserDirectory::new());
    let sessions = Arc::new(MemorySessionStore::new());
    let auth = AuthService::new(users.clone(), sessions).with_session_ttl(Duration::from_secs(1));
    let password = auth.hash_password("secret").unwrap();
    users
        .upsert(UserAccount {
            id: "u1".into(),
            username: "alice".into(),
            password,
            status: UserStatus::Active,
            permissions: vec![],
            perm_version: 1,
            deleted: false,
            attrs: AttrMap::new(),
            allowed_entries: vec![],
            locale: "zh-CN".into(),
        
            is_platform_admin: false,})
        .await
        .unwrap();

    let session = auth.login("alice", "secret").await.unwrap();
    assert!(session.expires_at_unix.is_some());
    // Force expiry by rewriting store record.
    let mut dead = session.clone();
    dead.expires_at_unix = Some(1);
    auth.sessions().create(dead).await.unwrap();
    let err = auth.authenticate(&session.session_id).await.unwrap_err();
    assert!(err.to_string().contains("expired") || err.to_string().contains("session missing"));
}
