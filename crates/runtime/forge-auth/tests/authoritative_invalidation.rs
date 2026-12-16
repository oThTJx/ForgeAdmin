//! Plan 02 Task 7 — authoritative principal state vs session snapshots.

use forge_auth::{
    AuthError, AuthService, MemorySessionStore, MemoryUserDirectory, PrincipalState, SessionStore,
    SessionValidator, UserAccount, UserDirectory, UserStatus,
};
use forge_kernel::core::{AttrMap, SessionInvalidation};
use std::sync::Arc;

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
            attrs: AttrMap::new(),
            allowed_entries: vec!["ops-console".into(), "partner".into()],
            locale: "zh-CN".into(),
        
            is_super_admin: false,})
        .await
        .unwrap();
    (users, sessions, auth)
}

#[tokio::test]
async fn disabled_after_login_rejects_old_session() {
    let (_users, _sessions, auth) = setup().await;
    let session = auth
        .login_with_entry("alice", "secret", Some("ops-console"))
        .await
        .unwrap();
    assert!(auth.authenticate(&session.session_id).await.is_ok());

    auth.disable_user("u1").await.unwrap();

    let err = auth.authenticate(&session.session_id).await.unwrap_err();
    assert!(
        matches!(
            err,
            AuthError::Unauthorized(code)
            if code.contains("disabled") || code.contains("session missing")
        ),
        "{err}"
    );
}

#[tokio::test]
async fn permission_change_increments_perm_version_and_stales_session() {
    let (_users, sessions, auth) = setup().await;
    let session = auth.login("alice", "secret").await.unwrap();
    assert_eq!(session.perm_version, 1);
    assert!(sessions.get(&session.session_id).await.unwrap().is_some());

    let version = auth
        .set_permissions("u1", vec!["users:write".into()])
        .await
        .unwrap();
    assert_eq!(version, 2);

    let err = auth.authenticate(&session.session_id).await.unwrap_err();
    assert!(
        err.to_string().contains("permission version stale"),
        "{err}"
    );
}

#[tokio::test]
async fn entry_allowlist_change_revokes_sessions() {
    let (_users, sessions, auth) = setup().await;
    let session = auth
        .login_with_entry("alice", "secret", Some("ops-console"))
        .await
        .unwrap();
    assert!(sessions.get(&session.session_id).await.unwrap().is_some());

    auth.set_allowed_entries("u1", vec!["partner".into()])
        .await
        .unwrap();

    assert!(
        sessions.get(&session.session_id).await.unwrap().is_none(),
        "entry allow-list change must revoke sessions"
    );
    let err = auth.authenticate(&session.session_id).await.unwrap_err();
    assert!(
        matches!(err, AuthError::Unauthorized(_)),
        "stale session must fail auth: {err}"
    );
}

#[tokio::test]
async fn entry_removed_from_allowlist_rejects_even_without_revoke() {
    let (users, sessions, auth) = setup().await;
    let session = auth
        .login_with_entry("alice", "secret", Some("ops-console"))
        .await
        .unwrap();

    // Authoritative directory change without going through AuthService helper.
    let mut user = users.find_by_id("u1").await.unwrap().unwrap();
    user.allowed_entries = vec!["partner".into()];
    users.save(user).await.unwrap();
    assert!(sessions.get(&session.session_id).await.unwrap().is_some());

    let err = auth.authenticate(&session.session_id).await.unwrap_err();
    assert!(
        err.to_string().contains("entry"),
        "expected entry denial, got {err}"
    );
}

#[tokio::test]
async fn password_reset_revokes_all_except_optional_active_session() {
    let (_users, sessions, auth) = setup().await;
    let keep = auth.login("alice", "secret").await.unwrap();
    let other = auth.login("alice", "secret").await.unwrap();

    auth.reset_password("u1", "new-secret-1", Some(&keep.session_id))
        .await
        .unwrap();

    assert!(sessions.get(&keep.session_id).await.unwrap().is_some());
    assert!(sessions.get(&other.session_id).await.unwrap().is_none());
    assert!(auth.authenticate(&keep.session_id).await.is_ok());
    assert!(auth.authenticate(&other.session_id).await.is_err());

    // Full reset (admin path) drops every session.
    let again = auth.login("alice", "new-secret-1").await.unwrap();
    auth.reset_password("u1", "newer-secret-2", None)
        .await
        .unwrap();
    assert!(sessions.get(&again.session_id).await.unwrap().is_none());
}

#[test]
fn session_validator_checks_active_version_and_entry() {
    let state = PrincipalState {
        user_id: "u1".into(),
        active: true,
        perm_version: 3,
        entry_allowlist: vec!["ops-console".into()],
    };
    let mut session = forge_auth::SessionRecord {
        session_id: "s1".into(),
        user_id: "u1".into(),
        permissions: vec![],
        perm_version: 3,
        entry_id: Some("ops-console".into()),
        created_at_unix: 1,
        expires_at_unix: None,
            tenant: forge_auth::TenantBinding::single_default(),
            app_key: None,

    product_id: None,

    };
    assert!(SessionValidator::validate_principal(&session, &state).is_ok());

    session.perm_version = 2;
    assert!(matches!(
        SessionValidator::validate_principal(&session, &state),
        Err(AuthError::Unauthorized("permission version stale"))
    ));

    session.perm_version = 3;
    session.entry_id = Some("ghost".into());
    assert!(matches!(
        SessionValidator::validate_principal(&session, &state),
        Err(AuthError::Unauthorized("entry_not_allowed"))
    ));

    let inactive = PrincipalState {
        active: false,
        ..state
    };
    session.entry_id = Some("ops-console".into());
    assert!(matches!(
        SessionValidator::validate_principal(&session, &inactive),
        Err(AuthError::Unauthorized("user disabled"))
    ));
}

#[tokio::test]
async fn session_invalidation_trait_bumps_and_revokes() {
    let (_users, sessions, auth) = setup().await;
    let session = auth.login("alice", "secret").await.unwrap();

    let version = SessionInvalidation::bump_perm_version(&auth, "u1")
        .await
        .unwrap();
    assert_eq!(version, 2);
    assert!(auth.authenticate(&session.session_id).await.is_err());

    let session2 = auth.login("alice", "secret").await.unwrap();
    SessionInvalidation::revoke_user_sessions(&auth, "u1")
        .await
        .unwrap();
    assert!(sessions.get(&session2.session_id).await.unwrap().is_none());
}
