use forge_auth::{
    AuthError, AuthService, MemorySessionStore, MemoryUserDirectory, UserAccount, UserStatus,
};
use forge_kernel::core::AttrMap;
use std::sync::Arc;

#[tokio::test]
async fn login_rejects_entry_not_on_allowlist() {
    let users = Arc::new(MemoryUserDirectory::new());
    let sessions = Arc::new(MemorySessionStore::new());
    let auth = AuthService::new(users.clone(), sessions);
    users
        .upsert(UserAccount {
            id: "alice".into(),
            username: "alice".into(),
            password: auth.hash_password("alice").unwrap(),
            status: UserStatus::Active,
            permissions: vec!["notes.access".into()],
            perm_version: 1,
            deleted: false,
            attrs: AttrMap::new(),
            allowed_entries: vec!["console".into()],
            locale: "zh-CN".into(),
        
            is_platform_admin: false,})
        .await
        .unwrap();

    let err = auth
        .login_with_entry("alice", "alice", Some("admin"))
        .await
        .expect_err("self-chosen admin entry");
    assert!(matches!(err, AuthError::Forbidden("entry_not_allowed")));

    let ok = auth
        .login_with_entry("alice", "alice", Some("console"))
        .await
        .expect("allowed entry");
    assert_eq!(ok.entry_id.as_deref(), Some("console"));

    let none = auth
        .login_with_entry("alice", "alice", None)
        .await
        .expect("no entry always ok");
    assert!(none.entry_id.is_none());
}
