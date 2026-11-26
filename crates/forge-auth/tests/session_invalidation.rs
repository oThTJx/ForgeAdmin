//! ADR-002 / ADR-007 — prove disable + perm_version invalidate sessions.

use forge_auth::{
    AuthService, MemorySessionStore, MemoryUserDirectory, SessionStore, UserAccount,
    UserDirectory, UserStatus,
};
use forge_core::AttrMap;
use std::sync::Arc;

fn setup() -> (
    Arc<MemoryUserDirectory>,
    Arc<MemorySessionStore>,
    AuthService<MemoryUserDirectory, MemorySessionStore>,
) {
    let users = Arc::new(MemoryUserDirectory::new());
    let sessions = Arc::new(MemorySessionStore::new());
    users
        .upsert(UserAccount {
            id: "u1".into(),
            username: "alice".into(),
            password: "secret".into(),
            status: UserStatus::Active,
            permissions: vec!["users:read".into()],
            perm_version: 1,
            deleted: false,
            attrs: AttrMap::new().set("site", "a"),
        })
        .unwrap();
    let auth = AuthService::new(users.clone(), sessions.clone());
    (users, sessions, auth)
}

#[test]
fn disable_user_rejects_existing_session() {
    let (_users, _sessions, auth) = setup();
    let session = auth.login("alice", "secret").unwrap();
    assert!(auth.authenticate(&session.session_id).is_ok());

    auth.disable_user("u1").unwrap();

    let err = auth.authenticate(&session.session_id).unwrap_err();
    let msg = err.to_string();
    assert!(
        msg.contains("session missing") || msg.contains("disabled"),
        "unexpected: {msg}"
    );
}

#[test]
fn perm_version_bump_rejects_old_session_without_manual_kick() {
    let (_users, sessions, auth) = setup();
    let session = auth.login("alice", "secret").unwrap();
    assert!(sessions.get(&session.session_id).unwrap().is_some());

    auth.set_permissions("u1", vec!["users:write".into()])
        .unwrap();

    let err = auth.authenticate(&session.session_id).unwrap_err();
    assert!(
        err.to_string().contains("permission version stale"),
        "unexpected: {err}"
    );
}

#[test]
fn authoritative_status_blocks_even_if_session_not_revoked() {
    let (users, sessions, auth) = setup();
    let session = auth.login("alice", "secret").unwrap();

    let mut user = users.find_by_id("u1").unwrap().unwrap();
    user.status = UserStatus::Disabled;
    users.save(user).unwrap();
    assert!(sessions.get(&session.session_id).unwrap().is_some());

    let err = auth.authenticate(&session.session_id).unwrap_err();
    assert!(err.to_string().contains("disabled"));
}

#[test]
fn login_binds_entry_and_copies_attrs() {
    let (_users, _sessions, auth) = setup();
    let session = auth
        .login_with_entry("alice", "secret", Some("ops-console"))
        .unwrap();
    let (_s, _u, identity) = auth.authenticate(&session.session_id).unwrap();
    assert_eq!(identity.entry.as_ref().map(|e| e.as_str()), Some("ops-console"));
    assert_eq!(identity.attrs.get("site"), Some("a"));
}
