use forge_auth::{
    AuthService, MemorySessionStore, MemoryUserDirectory, PasswordHasher, PlaintextPasswordHasher,
    UserAccount, UserStatus,
};
use forge_core::AttrMap;
use std::sync::Arc;

#[test]
fn plaintext_roundtrip() {
    let h = PlaintextPasswordHasher;
    let encoded = h.hash("secret").unwrap();
    assert_eq!(encoded, "secret");
    assert!(h.verify("secret", &encoded).unwrap());
    assert!(!h.verify("nope", &encoded).unwrap());
}

#[cfg(feature = "argon2")]
#[test]
fn argon2_roundtrip() {
    use forge_auth::Argon2PasswordHasher;
    let h = Argon2PasswordHasher;
    let encoded = h.hash("secret").unwrap();
    assert_ne!(encoded, "secret");
    assert!(encoded.starts_with("$argon2"));
    assert!(h.verify("secret", &encoded).unwrap());
    assert!(!h.verify("nope", &encoded).unwrap());
}

#[tokio::test]
async fn login_uses_hasher() {
    #[cfg(feature = "argon2")]
    let hasher: Arc<dyn PasswordHasher> = forge_auth::argon2_hasher();
    #[cfg(not(feature = "argon2"))]
    let hasher: Arc<dyn PasswordHasher> = Arc::new(PlaintextPasswordHasher);

    let users = Arc::new(MemoryUserDirectory::new());
    let sessions = Arc::new(MemorySessionStore::new());
    let auth = AuthService::new(users.clone(), sessions).with_hasher(hasher.clone());
    let encoded = auth.hash_password("secret").unwrap();
    users
        .upsert(UserAccount {
            id: "u1".into(),
            username: "alice".into(),
            password: encoded,
            status: UserStatus::Active,
            permissions: vec![],
            perm_version: 1,
            deleted: false,
            attrs: AttrMap::new(),
            allowed_entries: vec![],
        })
        .await
        .unwrap();

    assert!(auth.login("alice", "secret").await.is_ok());
    assert!(auth.login("alice", "wrong").await.is_err());
}
