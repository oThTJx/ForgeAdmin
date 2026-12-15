use forge_auth::{
    attempt_key, unix_now, AuthError, AuthService, LoginAttemptStore, MemoryLoginAttemptStore,
    MemorySessionStore, MemoryUserDirectory, PasswordHasher, UserAccount, UserStatus,
    HARD_FAILURES, HARD_LOCK_SECS, LOCK_SECS, MAX_FAILURES,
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
        
            is_platform_admin: false,})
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
    let key = attempt_key("alice", None);
    assert_eq!(guard.get(&key).await.unwrap().failures, 0);

    for _ in 0..MAX_FAILURES - 1 {
        let _ = auth.login("alice", "wrong").await;
    }
    auth.login("alice", "secret").await.expect("still open");
}

#[tokio::test]
async fn expired_soft_lock_keeps_failures_for_escalation() {
    let store = MemoryLoginAttemptStore::new();
    let past = unix_now().saturating_sub(LOCK_SECS * 2);
    let mut state = Default::default();
    for _ in 0..MAX_FAILURES {
        state = store.record_failure("bob", past).await.unwrap();
    }
    assert!(state.locked_until_unix.is_some());
    assert!(!state.is_locked(unix_now()), "lock expired long ago");

    let next = store.record_failure("bob", unix_now()).await.unwrap();
    assert_eq!(next.failures, MAX_FAILURES + 1);
    assert!(next.is_locked(unix_now()));
    assert!(next.retry_after_secs(unix_now()) <= LOCK_SECS);
}

#[tokio::test]
async fn lockout_is_scoped_by_client_ip() {
    let (auth, _) = service().await;
    let ip_a = Some("203.0.113.10");
    let ip_b = Some("198.51.100.20");

    for _ in 0..MAX_FAILURES {
        let err = auth
            .login_with_context("alice", "wrong", None, ip_a)
            .await
            .expect_err("bad password from A");
        assert!(matches!(err, AuthError::InvalidCredentials));
    }

    let locked = auth
        .login_with_context("alice", "secret", None, ip_a)
        .await
        .expect_err("A must be locked");
    assert!(matches!(locked, AuthError::Locked { .. }));

    auth.login_with_context("alice", "secret", None, ip_b)
        .await
        .expect("B must still authenticate");
}

#[tokio::test]
async fn ten_failures_from_same_ip_escalate_to_hard_lock() {
    let (auth, guard) = service().await;
    let ip = Some("203.0.113.55");
    let key = attempt_key("alice", ip);
    // Seed just under the hard tier with timestamps old enough that soft locks expired.
    let past = unix_now().saturating_sub(LOCK_SECS + 1);
    for _ in 0..HARD_FAILURES - 1 {
        guard.record_failure(&key, past).await.unwrap();
    }
    let seeded = guard.get(&key).await.unwrap();
    assert_eq!(seeded.failures, HARD_FAILURES - 1);
    assert!(!seeded.is_locked(unix_now()));

    let err = auth
        .login_with_context("alice", "wrong", None, ip)
        .await
        .expect_err("tenth failure");
    assert!(matches!(err, AuthError::InvalidCredentials));

    let state = guard.get(&key).await.unwrap();
    assert!(state.failures >= HARD_FAILURES);
    assert!(state.is_locked(unix_now()));
    let retry = state.retry_after_secs(unix_now());
    assert!(
        retry > LOCK_SECS && retry <= HARD_LOCK_SECS,
        "expected hard lock window, got retry_after={retry}"
    );
}
