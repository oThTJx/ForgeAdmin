//! Login lockout: consecutive failure tracking keyed by account + client IP.
//!
//! Policy: after [`MAX_FAILURES`] consecutive failures the key is locked for
//! [`LOCK_SECS`]; after [`HARD_FAILURES`] the lock escalates to [`HARD_LOCK_SECS`].
//! A successful login clears the counter. Expired locks clear the deadline but
//! keep the failure count so repeated abuse can escalate.

use crate::error::AuthResult;
use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Mutex;

pub const MAX_FAILURES: u32 = 5;
pub const LOCK_SECS: u64 = 15 * 60;
pub const HARD_FAILURES: u32 = 10;
pub const HARD_LOCK_SECS: u64 = 60 * 60;

/// Compose the store key for `(username, client_ip)`.
///
/// Username is case-folded; missing IP uses `"-"` so legacy callers without a
/// peer still share one bucket.
pub fn attempt_key(username: &str, ip: Option<&str>) -> String {
    let user = username.trim().to_lowercase();
    format!("{user}\u{1f}{}", ip.unwrap_or("-"))
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LoginAttempt {
    pub failures: u32,
    pub locked_until_unix: Option<u64>,
}

impl LoginAttempt {
    pub fn is_locked(&self, now: u64) -> bool {
        self.locked_until_unix.is_some_and(|t| t > now)
    }

    /// Seconds until the lock lifts (0 when not locked).
    pub fn retry_after_secs(&self, now: u64) -> u64 {
        self.locked_until_unix
            .map(|t| t.saturating_sub(now))
            .unwrap_or(0)
    }
}

/// Pure transition used by in-memory and SQL stores.
pub fn next_failure(mut state: LoginAttempt, now: u64) -> LoginAttempt {
    if state.locked_until_unix.is_some_and(|t| t <= now) {
        state.locked_until_unix = None;
    }
    state.failures = state.failures.saturating_add(1);
    if state.failures >= HARD_FAILURES {
        state.locked_until_unix = Some(now.saturating_add(HARD_LOCK_SECS));
    } else if state.failures >= MAX_FAILURES {
        state.locked_until_unix = Some(now.saturating_add(LOCK_SECS));
    }
    state
}

pub type LoginAttemptFuture<'a, T> = Pin<Box<dyn Future<Output = AuthResult<T>> + Send + 'a>>;

pub trait LoginAttemptStore: Send + Sync {
    fn get<'a>(&'a self, key: &'a str) -> LoginAttemptFuture<'a, LoginAttempt>;
    fn record_failure<'a>(&'a self, key: &'a str, now: u64)
        -> LoginAttemptFuture<'a, LoginAttempt>;
    fn clear<'a>(&'a self, key: &'a str) -> LoginAttemptFuture<'a, ()>;
}

#[derive(Default)]
pub struct MemoryLoginAttemptStore {
    inner: Mutex<HashMap<String, LoginAttempt>>,
}

impl MemoryLoginAttemptStore {
    pub fn new() -> Self {
        Self::default()
    }
}

impl LoginAttemptStore for MemoryLoginAttemptStore {
    fn get<'a>(&'a self, key: &'a str) -> LoginAttemptFuture<'a, LoginAttempt> {
        let state = self
            .inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(key)
            .copied()
            .unwrap_or_default();
        Box::pin(async move { Ok(state) })
    }

    fn record_failure<'a>(
        &'a self,
        key: &'a str,
        now: u64,
    ) -> LoginAttemptFuture<'a, LoginAttempt> {
        let mut map = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let next = next_failure(map.get(key).copied().unwrap_or_default(), now);
        map.insert(key.to_string(), next);
        Box::pin(async move { Ok(next) })
    }

    fn clear<'a>(&'a self, key: &'a str) -> LoginAttemptFuture<'a, ()> {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(key);
        Box::pin(async { Ok(()) })
    }
}

#[cfg(feature = "postgres")]
pub use pg::PgLoginAttemptStore;
#[cfg(feature = "postgres")]
pub use pg::SCHEMA_SQL as LOGIN_ATTEMPTS_SCHEMA_SQL;

#[cfg(feature = "postgres")]
mod pg {
    use super::{
        LoginAttempt, LoginAttemptFuture, LoginAttemptStore, HARD_FAILURES, HARD_LOCK_SECS,
        LOCK_SECS, MAX_FAILURES,
    };
    use forge_data_postgres::PgDatabase;

    pub const SCHEMA_SQL: &str = "CREATE TABLE IF NOT EXISTS forge_login_attempts (
    key TEXT PRIMARY KEY,
    failures INT NOT NULL,
    locked_until BIGINT,
    updated_at BIGINT NOT NULL
);";

    pub struct PgLoginAttemptStore {
        db: PgDatabase,
    }

    impl PgLoginAttemptStore {
        pub fn new(db: PgDatabase) -> Self {
            Self { db }
        }
    }

    fn map_sqlx(e: sqlx::Error) -> crate::error::AuthError {
        crate::error::AuthError::Message(format!("db: {e}"))
    }

    impl LoginAttemptStore for PgLoginAttemptStore {
        fn get<'a>(&'a self, key: &'a str) -> LoginAttemptFuture<'a, LoginAttempt> {
            Box::pin(async move {
                let row: Option<(i32, Option<i64>)> = sqlx::query_as(
                    "SELECT failures, locked_until FROM forge_login_attempts WHERE key = $1",
                )
                .bind(key)
                .fetch_optional(self.db.pool())
                .await
                .map_err(map_sqlx)?;
                Ok(row
                    .map(|(failures, locked_until)| LoginAttempt {
                        failures: failures.max(0) as u32,
                        locked_until_unix: locked_until.map(|v| v.max(0) as u64),
                    })
                    .unwrap_or_default())
            })
        }

        fn record_failure<'a>(
            &'a self,
            key: &'a str,
            now: u64,
        ) -> LoginAttemptFuture<'a, LoginAttempt> {
            Box::pin(async move {
                // One atomic upsert so concurrent attempts cannot lose counts.
                // Expired locks clear the deadline but keep failures for escalation.
                let (failures, locked_until): (i32, Option<i64>) = sqlx::query_as(
                    "INSERT INTO forge_login_attempts (key, failures, locked_until, updated_at)
                     VALUES ($1, 1, NULL, $2)
                     ON CONFLICT (key) DO UPDATE SET
                       failures = CASE
                         WHEN forge_login_attempts.locked_until IS NOT NULL
                              AND forge_login_attempts.locked_until > $2
                           THEN forge_login_attempts.failures
                         ELSE forge_login_attempts.failures + 1
                       END,
                       locked_until = CASE
                         WHEN forge_login_attempts.locked_until IS NOT NULL
                              AND forge_login_attempts.locked_until > $2
                           THEN forge_login_attempts.locked_until
                         WHEN (CASE
                             WHEN forge_login_attempts.locked_until IS NOT NULL
                                  AND forge_login_attempts.locked_until > $2
                               THEN forge_login_attempts.failures
                             ELSE forge_login_attempts.failures + 1
                           END) >= $5
                           THEN $2 + $6
                         WHEN (CASE
                             WHEN forge_login_attempts.locked_until IS NOT NULL
                                  AND forge_login_attempts.locked_until > $2
                               THEN forge_login_attempts.failures
                             ELSE forge_login_attempts.failures + 1
                           END) >= $3
                           THEN $2 + $4
                         ELSE NULL
                       END,
                       updated_at = $2
                     RETURNING failures, locked_until",
                )
                .bind(key)
                .bind(now as i64)
                .bind(MAX_FAILURES as i32)
                .bind(LOCK_SECS as i64)
                .bind(HARD_FAILURES as i32)
                .bind(HARD_LOCK_SECS as i64)
                .fetch_one(self.db.pool())
                .await
                .map_err(map_sqlx)?;
                Ok(LoginAttempt {
                    failures: failures.max(0) as u32,
                    locked_until_unix: locked_until.map(|v| v.max(0) as u64),
                })
            })
        }

        fn clear<'a>(&'a self, key: &'a str) -> LoginAttemptFuture<'a, ()> {
            Box::pin(async move {
                sqlx::query("DELETE FROM forge_login_attempts WHERE key = $1")
                    .bind(key)
                    .execute(self.db.pool())
                    .await
                    .map_err(map_sqlx)?;
                Ok(())
            })
        }
    }
}
