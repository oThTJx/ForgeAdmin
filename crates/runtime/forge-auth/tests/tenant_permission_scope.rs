//! Tenant sessions carry the bound membership's permission snapshot, not the
//! account-level union across every tenant.

use forge_auth::{
    AuthService, MemorySessionStore, MemoryUserDirectory, SessionRecord, SessionStore,
    TenantBinding, UserAccount, UserDirectory, UserStatus,
};
use forge_kernel::core::{AttrMap, Identity};

#[tokio::test]
async fn tenant_session_uses_membership_snapshot() {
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
        .create(SessionRecord {
            session_id: "s1".into(),
            user_id: "u1".into(),
            permissions: vec!["membership.only".into()],
            perm_version: 1,
            entry_id: Some("admin".into()),
            created_at_unix: 0,
            expires_at_unix: None,
            tenant: TenantBinding::tenant("t1"),
            app_key: None,
            product_id: None,
        })
        .await
        .unwrap();

    let auth = AuthService::new(users, sessions);
    let (_session, user, identity) = auth.authenticate("s1").await.unwrap();
    assert_eq!(user.permissions, vec!["membership.only".to_string()]);
    assert_eq!(identity.user_id.as_deref(), Some("u1"));
    let _ = Identity::default();
}
