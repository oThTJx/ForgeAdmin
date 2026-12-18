//! Sessions carry no permission snapshot; authenticated principals resolve
//! authorization from the directory/catalog on every request.

use forge_auth::{
    AuthService, MemorySessionStore, MemoryUserDirectory, SessionRecord, SessionStore,
    TenantBinding, UserAccount, UserDirectory, UserStatus,
};
use forge_kernel::core::{AttrMap, Identity};

#[tokio::test]
async fn session_does_not_store_a_permission_snapshot() {
    let users = std::sync::Arc::new(MemoryUserDirectory::new());
    let sessions = std::sync::Arc::new(MemorySessionStore::new());
    users
        .save(UserAccount {
            id: "u1".into(),
            username: "u1".into(),
            password: "x".into(),
            status: UserStatus::Active,
            permissions: vec!["account.union".into()],
            perm_version: 1,
            deleted: false,
            attrs: AttrMap::new(),
            allowed_entries: vec!["admin".into()],
            locale: "zh-CN".into(),
            is_super_admin: false,
        })
        .await
        .unwrap();
    sessions
        .create(
            SessionRecord::build(
                "s1",
                "u1",
                vec!["membership.only".into()],
                1,
                Some("admin".into()),
                0,
                None,
                TenantBinding::tenant("t1"),
                None,
            )
            .unwrap(),
        )
        .await
        .unwrap();

    let auth = AuthService::new(users, sessions);
    let (_session, user, identity) = auth.authenticate("s1").await.unwrap();
    // The directory account is the authority; the session never overrides it
    // with a stale snapshot.
    assert_eq!(user.permissions, vec!["account.union".to_string()]);
    assert_eq!(identity.user_id.as_deref(), Some("u1"));
    let _ = Identity::default();
}
