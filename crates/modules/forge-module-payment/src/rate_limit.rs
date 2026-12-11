use crate::service::PaymentClock;
use forge_module_payment_api::{PaymentError, PaymentFuture};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

pub trait PaymentRateLimiter: Send + Sync {
    /// Returns true when the hit is allowed; false when the window is exhausted.
    fn hit<'a>(
        &'a self,
        key: &'a str,
        limit: u32,
        window_secs: u64,
    ) -> PaymentFuture<'a, bool>;

    /// Deletes rows whose window started before the cutoff. Bounded by `limit`.
    fn prune_before<'a>(&'a self, cutoff_unix: u64, limit: u64) -> PaymentFuture<'a, u64>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PaymentRateLimits {
    pub create_per_minute: u32,
    pub refund_per_minute: u32,
    pub webhook_per_minute: u32,
}

impl Default for PaymentRateLimits {
    fn default() -> Self {
        Self {
            create_per_minute: 10,
            refund_per_minute: 5,
            webhook_per_minute: 6_000,
        }
    }
}

#[derive(Clone)]
pub struct MemoryPaymentRateLimiter {
    clock: Arc<dyn PaymentClock>,
    windows: Arc<Mutex<BTreeMap<String, (u64, u32)>>>,
}

impl MemoryPaymentRateLimiter {
    pub fn new(clock: Arc<dyn PaymentClock>) -> Self {
        Self {
            clock,
            windows: Arc::new(Mutex::new(BTreeMap::new())),
        }
    }
}

impl PaymentRateLimiter for MemoryPaymentRateLimiter {
    fn hit<'a>(
        &'a self,
        key: &'a str,
        limit: u32,
        window_secs: u64,
    ) -> PaymentFuture<'a, bool> {
        Box::pin(async move {
            let now = self.clock.now_unix();
            let mut guard = self
                .windows
                .lock()
                .map_err(|_| PaymentError::Unavailable("rate limiter lock poisoned".into()))?;
            let entry = guard.entry(key.to_string()).or_insert((now, 0));
            if now.saturating_sub(entry.0) >= window_secs {
                *entry = (now, 0);
            }
            if entry.1 >= limit {
                return Ok(false);
            }
            entry.1 = entry.1.saturating_add(1);
            Ok(true)
        })
    }

    fn prune_before<'a>(&'a self, cutoff_unix: u64, limit: u64) -> PaymentFuture<'a, u64> {
        Box::pin(async move {
            let mut guard = self
                .windows
                .lock()
                .map_err(|_| PaymentError::Unavailable("rate limiter lock poisoned".into()))?;
            let stale: Vec<_> = guard
                .iter()
                .filter(|(_, (started, _))| *started < cutoff_unix)
                .map(|(key, _)| key.clone())
                .take(limit as usize)
                .collect();
            let removed = stale.len() as u64;
            for key in stale {
                guard.remove(&key);
            }
            Ok(removed)
        })
    }
}

#[cfg(feature = "postgres")]
mod postgres {
    use super::PaymentRateLimiter;
    use crate::service::PaymentClock;
    use forge_data_postgres::PgDatabase;
    use forge_module_payment_api::{PaymentError, PaymentFuture};
    use std::sync::Arc;

    #[derive(Clone)]
    pub struct PgPaymentRateLimiter {
        db: PgDatabase,
        clock: Arc<dyn PaymentClock>,
    }

    impl PgPaymentRateLimiter {
        pub fn new(db: PgDatabase, clock: Arc<dyn PaymentClock>) -> Self {
            Self { db, clock }
        }
    }

    impl PaymentRateLimiter for PgPaymentRateLimiter {
        fn hit<'a>(
            &'a self,
            key: &'a str,
            limit: u32,
            window_secs: u64,
        ) -> PaymentFuture<'a, bool> {
            Box::pin(async move {
                let now = self.clock.now_unix() as i64;
                let window_cutoff = now.saturating_sub(window_secs as i64);
                let count: i32 = sqlx::query_scalar(
                    r#"
INSERT INTO payment_rate_limits (scope_key, window_started_at, count)
VALUES ($1, to_timestamp($2), 1)
ON CONFLICT (scope_key) DO UPDATE SET
  window_started_at = CASE
    WHEN EXTRACT(EPOCH FROM payment_rate_limits.window_started_at)::bigint <= $3
    THEN to_timestamp($2)
    ELSE payment_rate_limits.window_started_at
  END,
  count = CASE
    WHEN EXTRACT(EPOCH FROM payment_rate_limits.window_started_at)::bigint <= $3
    THEN 1
    ELSE payment_rate_limits.count + 1
  END
RETURNING count
"#,
                )
                .bind(key)
                .bind(now)
                .bind(window_cutoff)
                .fetch_one(self.db.pool())
                .await
                .map_err(|error| PaymentError::Unavailable(error.to_string()))?;
                Ok((count as u32) <= limit)
            })
        }

        fn prune_before<'a>(&'a self, cutoff_unix: u64, limit: u64) -> PaymentFuture<'a, u64> {
            Box::pin(async move {
                let result = sqlx::query(
                    r#"
DELETE FROM payment_rate_limits
 WHERE ctid IN (
   SELECT ctid FROM payment_rate_limits
    WHERE window_started_at < to_timestamp($1)
    LIMIT $2
 )
"#,
                )
                .bind(cutoff_unix as i64)
                .bind(limit as i64)
                .execute(self.db.pool())
                .await
                .map_err(|error| PaymentError::Unavailable(error.to_string()))?;
                Ok(result.rows_affected())
            })
        }
    }
}

#[cfg(feature = "postgres")]
pub use postgres::PgPaymentRateLimiter;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::service::PaymentClock;
    use std::sync::atomic::{AtomicU64, Ordering};

    struct MutableClock(AtomicU64);

    impl PaymentClock for MutableClock {
        fn now_unix(&self) -> u64 {
            self.0.load(Ordering::SeqCst)
        }
    }

    #[tokio::test]
    async fn memory_limiter_resets_after_window() {
        let clock = Arc::new(MutableClock(AtomicU64::new(1_000)));
        let limiter = MemoryPaymentRateLimiter::new(clock.clone());
        assert!(limiter.hit("k", 2, 60).await.unwrap());
        assert!(limiter.hit("k", 2, 60).await.unwrap());
        assert!(!limiter.hit("k", 2, 60).await.unwrap());
        clock.0.store(1_061, Ordering::SeqCst);
        assert!(limiter.hit("k", 2, 60).await.unwrap());
    }
}
