use forge_auth::{
    unix_now, AuthError, AuthService, LoginAttemptStore, MemoryLoginAttemptStore,
    MemorySessionStore, MemoryUserDirectory, PasswordHasher, UserAccount, UserStatus, LOCK_SECS,
    MAX_FAILURES,
};
use forge_kernel::core::AttrMap;
use std::sync::Arc;

fn hasher() -> Arc<dyn PasswordHasher> {
    forge_auth::plaintext_hasher()
}

async fn service() -> (
    AuthService<MemoryUserDirectory, MemorySessionStore>,
    Arc<MemoryLoginAttemptStore>,
) {
    let users = Arc::new(MemoryUserDirectory::new());
    let sessions = Arc::new(MemorySessionStore::new());
    let guard = Arc::new(MemoryLoginAttemptStore::new());
    let auth = AuthService::new(users.clone(), sessions)
        .with_hasher(hasher())
        .with_login_attempts(guard.clone());
    users
        .upsert(UserAccount {
            id: "alice".into(),
            username: "alice".into(),
            password: auth.hash_password("secret").unwrap(),
            status: UserStatus::Active,
            permissions: vec!["notes.access".into()],
            perm_version: 1,
            deleted: false,
            attrs: AttrMap::new(),
            allowed_entries: vec![],
            locale: "zh-CN".into(),
        })
        .await
        .unwrap();
    (auth, guard)
}

#[tokio::test]
async fn locks_after_max_failures_and_rejects_correct_password() {
    let (auth, _) = service().await;
    for _ in 0..MAX_FAILURES {
        let err = auth
            .login("alice", "wrong")
            .await
            .expect_err("bad password");
        assert!(matches!(err, AuthError::InvalidCredentials));
    }
    let err = auth
        .login("alice", "secret")
        .await
        .expect_err("locked despite correct password");
    match err {
        AuthError::Locked { retry_after_secs } => {
            assert!(retry_after_secs > 0 && retry_after_secs <= LOCK_SECS);
        }
        other => panic!("expected Locked, got {other:?}"),
    }
}

#[tokio::test]
async fn key_is_case_folded() {
    let (auth, _) = service().await;
    for _ in 0..MAX_FAILURES {
        let _ = auth.login("ALICE", "wrong").await;
    }
    let err = auth.login("alice", "secret").await.expect_err("locked");
    assert!(matches!(err, AuthError::Locked { .. }));
}

#[tokio::test]
async fn success_clears_failure_counter() {
    let (auth, guard) = service().await;
    for _ in 0..MAX_FAILURES - 1 {
        let _ = auth.login("alice", "wrong").await;
    }
    auth.login("alice", "secret").await.expect("login");
    assert_eq!(guard.get("alice").await.unwrap().failures, 0);

    // Counter was reset: another four failures must not lock.
    for _ in 0..MAX_FAILURES - 1 {
        let _ = auth.login("alice", "wrong").await;
    }
    auth.login("alice", "secret").await.expect("still open");
}

#[tokio::test]
async fn expired_lock_resets_on_next_failure() {
    let store = MemoryLoginAttemptStore::new();
    let past = unix_now().saturating_sub(LOCK_SECS * 2);
    let mut state = Default::default();
    for _ in 0..MAX_FAILURES {
        state = store.record_failure("bob", past).await.unwrap();
    }
    assert!(state.locked_until_unix.is_some());
    assert!(!state.is_locked(unix_now()), "lock expired long ago");

    let next = store.record_failure("bob", unix_now()).await.unwrap();
    assert_eq!(next.failures, 1);
    assert!(next.locked_until_unix.is_none());
}
