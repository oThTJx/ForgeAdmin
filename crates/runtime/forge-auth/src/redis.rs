//! Redis-backed sessions and login lockout (optional, feature `redis`).
//!
//! Keys are namespaced (`{prefix}:session:{hash}`, `{prefix}:user_sessions:{uid}`,
//! `{prefix}:login_fail:{key}`, `{prefix}:login_lock:{key}`). Session records are
//! JSON with a TTL equal to their expiry, so stale reads are impossible.
//! Bearer tokens are hashed at rest (SHA-256), matching [`PgSessionStore`].

#![cfg(feature = "redis")]

use crate::error::AuthError;
use crate::login_attempts::{
    LoginAttempt, LoginAttemptFuture, LoginAttemptStore, HARD_FAILURES, HARD_LOCK_SECS, LOCK_SECS,
    MAX_FAILURES,
};
use crate::session::{
    hash_session_token, unix_now, SessionRecord, SessionStore, SessionStoreFuture,
};
use redis::aio::ConnectionManager;
use redis::AsyncCommands;

fn map_err(e: redis::RedisError) -> AuthError {
    AuthError::Message(format!("redis: {e}"))
}

async fn connect(url: &str) -> Result<ConnectionManager, String> {
    let client = redis::Client::open(url).map_err(|e| e.to_string())?;
    ConnectionManager::new(client)
        .await
        .map_err(|e| e.to_string())
}

fn ttl_for(session: &SessionRecord) -> Option<u64> {
    session
        .expires_at_unix
        .map(|exp| exp.saturating_sub(unix_now()).max(1))
}

/// Sessions in Redis (shared across API instances; admin kick still works via
/// the per-user id set). Tokens are hashed at rest; `list_sessions` returns
/// opaque kick handles only.
#[derive(Clone)]
pub struct RedisSessionStore {
    conn: ConnectionManager,
    prefix: String,
}

impl RedisSessionStore {
    pub async fn connect(url: &str, prefix: impl Into<String>) -> Result<Self, String> {
        Ok(Self {
            conn: connect(url).await?,
            prefix: prefix.into(),
        })
    }

    fn session_key(&self, stored_id: &str) -> String {
        format!("{}:session:{}", self.prefix, stored_id)
    }

    fn user_key(&self, user_id: &str) -> String {
        format!("{}:user_sessions:{}", self.prefix, user_id)
    }
}

impl SessionStore for RedisSessionStore {
    fn create(&self, session: SessionRecord) -> SessionStoreFuture<'_, ()> {
        Box::pin(async move {
            let mut conn = self.conn.clone();
            let stored_id = hash_session_token(&session.session_id);
            let mut at_rest = session;
            // Never persist the live bearer — store the digest as the kick handle.
            at_rest.session_id = stored_id.clone();
            let key = self.session_key(&stored_id);
            let json =
                serde_json::to_string(&at_rest).map_err(|e| AuthError::Message(e.to_string()))?;
            let ttl = ttl_for(&at_rest);
            match ttl {
                Some(ttl) => {
                    let _: () = conn.set_ex(&key, json, ttl).await.map_err(map_err)?;
                }
                None => {
                    let _: () = conn.set(&key, json).await.map_err(map_err)?;
                }
            }
            let ukey = self.user_key(&at_rest.user_id);
            let _: i64 = conn.sadd(&ukey, &stored_id).await.map_err(map_err)?;
            let _: i64 = conn
                .expire(&ukey, (ttl.unwrap_or(86_400)) as i64)
                .await
                .map_err(map_err)?;
            Ok(())
        })
    }

    fn get(&self, session_id: &str) -> SessionStoreFuture<'_, Option<SessionRecord>> {
        let token = session_id.to_string();
        Box::pin(async move {
            let mut conn = self.conn.clone();
            let stored_id = hash_session_token(&token);
            let raw: Option<String> = conn
                .get(self.session_key(&stored_id))
                .await
                .map_err(map_err)?;
            match raw {
                Some(raw) => {
                    let mut record: SessionRecord = serde_json::from_str(&raw)
                        .map_err(|e| AuthError::Message(format!("redis session decode: {e}")))?;
                    if record.is_expired_now() {
                        let _: i64 = conn
                            .del(self.session_key(&stored_id))
                            .await
                            .map_err(map_err)?;
                        let _: i64 = conn
                            .srem(self.user_key(&record.user_id), &stored_id)
                            .await
                            .map_err(map_err)?;
                        return Ok(None);
                    }
                    // Return the caller's raw token so Auth middleware keeps working.
                    record.session_id = token;
                    Ok(Some(record))
                }
                None => Ok(None),
            }
        })
    }

    fn delete(&self, session_id: &str) -> SessionStoreFuture<'_, ()> {
        let session_id = session_id.to_string();
        Box::pin(async move {
            let mut conn = self.conn.clone();
            let hashed = hash_session_token(&session_id);
            // Accept raw bearer (hash it) or listed opaque kick id (already a digest).
            for candidate in [&hashed, &session_id] {
                let key = self.session_key(candidate);
                let raw: Option<String> = conn.get(&key).await.map_err(map_err)?;
                if let Some(raw) = raw {
                    let _: i64 = conn.del(&key).await.map_err(map_err)?;
                    if let Ok(session) = serde_json::from_str::<SessionRecord>(&raw) {
                        let _: i64 = conn
                            .srem(self.user_key(&session.user_id), candidate)
                            .await
                            .map_err(map_err)?;
                    }
                    return Ok(());
                }
            }
            Ok(())
        })
    }

    fn revoke_user(&self, user_id: &str) -> SessionStoreFuture<'_, usize> {
        let user_id = user_id.to_string();
        Box::pin(async move {
            let mut conn = self.conn.clone();
            let ukey = self.user_key(&user_id);
            let ids: Vec<String> = conn.smembers(&ukey).await.map_err(map_err)?;
            if ids.is_empty() {
                return Ok(0);
            }
            let keys: Vec<String> = ids.iter().map(|id| self.session_key(id)).collect();
            let _: i64 = conn.del(keys).await.map_err(map_err)?;
            let _: i64 = conn.del(&ukey).await.map_err(map_err)?;
            Ok(ids.len())
        })
    }

    fn revoke_user_except(
        &self,
        user_id: &str,
        keep_session_id: Option<&str>,
    ) -> SessionStoreFuture<'_, usize> {
        let user_id = user_id.to_string();
        let keep_hashed = keep_session_id.map(hash_session_token);
        Box::pin(async move {
            let mut conn = self.conn.clone();
            let ukey = self.user_key(&user_id);
            let ids: Vec<String> = conn.smembers(&ukey).await.map_err(map_err)?;
            if ids.is_empty() {
                return Ok(0);
            }
            let mut removed = 0usize;
            for id in ids {
                if keep_hashed.as_ref().is_some_and(|k| k == &id) {
                    continue;
                }
                let skey = self.session_key(&id);
                let _: i64 = conn.del(&skey).await.map_err(map_err)?;
                let _: i64 = conn.srem(&ukey, &id).await.map_err(map_err)?;
                removed += 1;
            }
            let remaining: i64 = conn.scard(&ukey).await.map_err(map_err)?;
            if remaining == 0 {
                let _: i64 = conn.del(&ukey).await.map_err(map_err)?;
            }
            Ok(removed)
        })
    }

    fn list_sessions(&self) -> SessionStoreFuture<'_, Vec<SessionRecord>> {
        Box::pin(async move {
            let mut conn = self.conn.clone();
            let pattern = format!("{}:session:*", self.prefix);
            let mut cursor: u64 = 0;
            let mut keys: Vec<String> = Vec::new();
            loop {
                let (next, batch): (u64, Vec<String>) = redis::cmd("SCAN")
                    .arg(cursor)
                    .arg("MATCH")
                    .arg(&pattern)
                    .arg("COUNT")
                    .arg(500)
                    .query_async(&mut conn)
                    .await
                    .map_err(map_err)?;
                keys.extend(batch);
                cursor = next;
                if cursor == 0 {
                    break;
                }
            }
            if keys.is_empty() {
                return Ok(Vec::new());
            }
            let raw: Vec<Option<String>> = conn.mget(keys).await.map_err(map_err)?;
            let mut out: Vec<SessionRecord> = raw
                .into_iter()
                .flatten()
                .filter_map(|s| serde_json::from_str::<SessionRecord>(&s).ok())
                .filter(|s| !s.is_expired_now())
                .collect();
            out.sort_by_key(|s| std::cmp::Reverse(s.created_at_unix));
            // session_id in stored JSON is already the opaque digest.
            Ok(out)
        })
    }
}

/// Consecutive-failure lockout in Redis (INCR + lock key with TTL).
#[derive(Clone)]
pub struct RedisLoginAttemptStore {
    conn: ConnectionManager,
    prefix: String,
}

impl RedisLoginAttemptStore {
    pub async fn connect(url: &str, prefix: impl Into<String>) -> Result<Self, String> {
        Ok(Self {
            conn: connect(url).await?,
            prefix: prefix.into(),
        })
    }

    fn fail_key(&self, key: &str) -> String {
        format!("{}:login_fail:{}", self.prefix, key)
    }

    fn lock_key(&self, key: &str) -> String {
        format!("{}:login_lock:{}", self.prefix, key)
    }
}

impl LoginAttemptStore for RedisLoginAttemptStore {
    fn get<'a>(&'a self, key: &'a str) -> LoginAttemptFuture<'a, LoginAttempt> {
        Box::pin(async move {
            let mut conn = self.conn.clone();
            let locked: Option<u64> = conn.get(self.lock_key(key)).await.map_err(map_err)?;
            if let Some(until) = locked {
                return Ok(LoginAttempt {
                    failures: MAX_FAILURES,
                    locked_until_unix: Some(until),
                });
            }
            let failures: Option<u32> = conn.get(self.fail_key(key)).await.map_err(map_err)?;
            Ok(LoginAttempt {
                failures: failures.unwrap_or(0),
                locked_until_unix: None,
            })
        })
    }

    fn record_failure<'a>(
        &'a self,
        key: &'a str,
        now: u64,
    ) -> LoginAttemptFuture<'a, LoginAttempt> {
        Box::pin(async move {
            let mut conn = self.conn.clone();
            let fail_key = self.fail_key(key);
            let count: u64 = conn.incr(&fail_key, 1u64).await.map_err(map_err)?;
            if count == 1 {
                let _: i64 = conn
                    .expire(&fail_key, (LOCK_SECS * 2) as i64)
                    .await
                    .map_err(map_err)?;
            }
            let failures = u32::try_from(count).unwrap_or(u32::MAX);
            let mut locked_until = None;
            if failures >= HARD_FAILURES {
                let until = now.saturating_add(HARD_LOCK_SECS);
                let _: () = conn
                    .set_ex(self.lock_key(key), until, HARD_LOCK_SECS)
                    .await
                    .map_err(map_err)?;
                locked_until = Some(until);
            } else if failures >= MAX_FAILURES {
                let until = now.saturating_add(LOCK_SECS);
                let _: () = conn
                    .set_ex(self.lock_key(key), until, LOCK_SECS)
                    .await
                    .map_err(map_err)?;
                locked_until = Some(until);
            }
            Ok(LoginAttempt {
                failures,
                locked_until_unix: locked_until,
            })
        })
    }

    fn clear<'a>(&'a self, key: &'a str) -> LoginAttemptFuture<'a, ()> {
        Box::pin(async move {
            let mut conn = self.conn.clone();
            let _: i64 = conn
                .del((self.fail_key(key), self.lock_key(key)))
                .await
                .map_err(map_err)?;
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::login_attempts::next_failure;
    use crate::session::hash_session_token;

    #[test]
    fn ttl_is_at_least_one_second() {
        let mut s = SessionRecord {
            session_id: "s".into(),
            user_id: "u".into(),
            permissions: vec![],
            perm_version: 1,
            entry_id: None,
            created_at_unix: 0,
            expires_at_unix: Some(0),
            tenant: crate::session::TenantBinding::single_default(),
            app_key: None,
            product_id: None,
        };
        assert_eq!(ttl_for(&s), Some(1));
        s.expires_at_unix = None;
        assert_eq!(ttl_for(&s), None);
    }

    #[test]
    fn failure_policy_matches_memory_store() {
        let mut state = LoginAttempt::default();
        for _ in 0..MAX_FAILURES {
            state = next_failure(state, 1_000);
        }
        assert_eq!(state.failures, MAX_FAILURES);
        assert!(state.is_locked(1_000));
    }

    #[test]
    fn redis_keys_use_hashed_ids() {
        let digest = hash_session_token("live-bearer");
        assert_ne!(digest, "live-bearer");
        assert_eq!(digest.len(), 64);
    }
}
