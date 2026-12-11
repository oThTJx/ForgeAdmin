//! Durable claim → commit → release idempotency keys.

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

pub type IdempotencyFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, String>> + Send + 'a>>;

/// Daily GC job name (purge rows older than 30 days).
pub const JOB_IDEMPOTENCY_GC: &str = "messaging.idempotency_gc";

pub const SCOPE_NOTIFY: &str = "notify";
pub const SCOPE_CAMPAIGN: &str = "campaign";

/// Ledger fragment v6 — idempotency + opt-outs + suppression source/normalization.
pub const SCHEMA_SQL_V6: &str = r#"
CREATE TABLE IF NOT EXISTS messaging_idempotency (
    scope TEXT NOT NULL,
    key TEXT NOT NULL,
    subject_id TEXT NOT NULL DEFAULT '',
    payload_hash TEXT NOT NULL,
    created_at BIGINT NOT NULL,
    PRIMARY KEY (scope, key)
);
CREATE TABLE IF NOT EXISTS messaging_optouts (
    user_id TEXT NOT NULL,
    channel TEXT NOT NULL,
    source TEXT NOT NULL,
    created_at BIGINT NOT NULL,
    PRIMARY KEY (user_id, channel)
);
ALTER TABLE messaging_suppressions
    ADD COLUMN IF NOT EXISTS source TEXT NOT NULL DEFAULT 'admin';
DELETE FROM messaging_suppressions a USING messaging_suppressions b
WHERE a.channel = b.channel
  AND (
    CASE
      WHEN a.channel = 'email' THEN lower(trim(a.address))
      WHEN a.channel = 'sms' THEN regexp_replace(a.address, '[^0-9+]', '', 'g')
      ELSE a.address
    END
  ) = (
    CASE
      WHEN b.channel = 'email' THEN lower(trim(b.address))
      WHEN b.channel = 'sms' THEN regexp_replace(b.address, '[^0-9+]', '', 'g')
      ELSE b.address
    END
  )
  AND (a.created_at < b.created_at OR (a.created_at = b.created_at AND a.id < b.id));
UPDATE messaging_suppressions
SET address = CASE
    WHEN channel = 'email' THEN lower(trim(address))
    WHEN channel = 'sms' THEN regexp_replace(address, '[^0-9+]', '', 'g')
    ELSE address
END;
DROP INDEX IF EXISTS messaging_suppressions_addr_idx;
CREATE UNIQUE INDEX IF NOT EXISTS messaging_suppressions_addr_idx
    ON messaging_suppressions (channel, address);
"#;

/// Ledger fragment v7 — backfill legacy campaign idempotency keys.
pub const SCHEMA_SQL_V7: &str = r#"
INSERT INTO messaging_idempotency (scope, key, subject_id, payload_hash, created_at)
SELECT 'campaign', idempotency_key, id, '', created_at
FROM messaging_campaigns
WHERE idempotency_key IS NOT NULL
ON CONFLICT DO NOTHING;
"#;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClaimOutcome {
    New,
    Replay { subject_id: String },
    InProgress,
    Conflict,
}

pub trait IdempotencyStore: Send + Sync {
    fn claim<'a>(
        &'a self,
        scope: &'a str,
        key: &'a str,
        payload_hash: &'a str,
    ) -> IdempotencyFuture<'a, ClaimOutcome>;
    fn commit<'a>(
        &'a self,
        scope: &'a str,
        key: &'a str,
        subject_id: &'a str,
    ) -> IdempotencyFuture<'a, ()>;
    fn release<'a>(&'a self, scope: &'a str, key: &'a str) -> IdempotencyFuture<'a, ()>;
    fn purge_before<'a>(&'a self, cutoff: u64) -> IdempotencyFuture<'a, u64>;
}

#[derive(Clone, Debug)]
struct IdemRow {
    subject_id: String,
    payload_hash: String,
    created_at: u64,
}

#[derive(Default)]
pub struct MemoryIdempotencyStore {
    inner: Mutex<HashMap<(String, String), IdemRow>>,
}

impl MemoryIdempotencyStore {
    pub fn new() -> Self {
        Self::default()
    }
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn decide_conflict(existing: &IdemRow, payload_hash: &str) -> ClaimOutcome {
    if existing.subject_id.is_empty() {
        return ClaimOutcome::InProgress;
    }
    // Legacy backfill rows (`payload_hash=''`) replay without comparison.
    if existing.payload_hash.is_empty() || existing.payload_hash == payload_hash {
        ClaimOutcome::Replay {
            subject_id: existing.subject_id.clone(),
        }
    } else {
        ClaimOutcome::Conflict
    }
}

impl IdempotencyStore for MemoryIdempotencyStore {
    fn claim<'a>(
        &'a self,
        scope: &'a str,
        key: &'a str,
        payload_hash: &'a str,
    ) -> IdempotencyFuture<'a, ClaimOutcome> {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let map_key = (scope.to_string(), key.to_string());
        if let Some(existing) = g.get(&map_key) {
            let outcome = decide_conflict(existing, payload_hash);
            return Box::pin(async move { Ok(outcome) });
        }
        g.insert(
            map_key,
            IdemRow {
                subject_id: String::new(),
                payload_hash: payload_hash.to_string(),
                created_at: unix_now(),
            },
        );
        Box::pin(async { Ok(ClaimOutcome::New) })
    }

    fn commit<'a>(
        &'a self,
        scope: &'a str,
        key: &'a str,
        subject_id: &'a str,
    ) -> IdempotencyFuture<'a, ()> {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(row) = g.get_mut(&(scope.to_string(), key.to_string())) {
            row.subject_id = subject_id.to_string();
        }
        Box::pin(async { Ok(()) })
    }

    fn release<'a>(&'a self, scope: &'a str, key: &'a str) -> IdempotencyFuture<'a, ()> {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&(scope.to_string(), key.to_string()));
        Box::pin(async { Ok(()) })
    }

    fn purge_before<'a>(&'a self, cutoff: u64) -> IdempotencyFuture<'a, u64> {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let before = g.len();
        g.retain(|_, row| row.created_at >= cutoff);
        let removed = (before - g.len()) as u64;
        Box::pin(async move { Ok(removed) })
    }
}

/// SHA-256 hex digest of a stable JSON payload.
pub fn payload_hash_json(value: &serde_json::Value) -> String {
    use sha2::{Digest, Sha256};
    let bytes = serde_json::to_vec(value).unwrap_or_default();
    let digest = Sha256::digest(&bytes);
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(feature = "postgres")]
mod pg {
    use super::*;
    use forge_data_postgres::PgDatabase;

    pub struct PgIdempotencyStore {
        db: PgDatabase,
    }

    impl PgIdempotencyStore {
        pub fn new(db: PgDatabase) -> Self {
            Self { db }
        }
    }

    fn map_sqlx(e: sqlx::Error) -> String {
        format!("db: {e}")
    }

    impl IdempotencyStore for PgIdempotencyStore {
        fn claim<'a>(
            &'a self,
            scope: &'a str,
            key: &'a str,
            payload_hash: &'a str,
        ) -> IdempotencyFuture<'a, ClaimOutcome> {
            Box::pin(async move {
                let inserted = sqlx::query(
                    "INSERT INTO messaging_idempotency (scope, key, subject_id, payload_hash, created_at)
                     VALUES ($1, $2, '', $3, $4)
                     ON CONFLICT DO NOTHING",
                )
                .bind(scope)
                .bind(key)
                .bind(payload_hash)
                .bind(unix_now() as i64)
                .execute(self.db.pool())
                .await
                .map_err(map_sqlx)?
                .rows_affected();
                if inserted > 0 {
                    return Ok(ClaimOutcome::New);
                }
                let row: Option<(String, String)> = sqlx::query_as(
                    "SELECT subject_id, payload_hash FROM messaging_idempotency
                     WHERE scope = $1 AND key = $2",
                )
                .bind(scope)
                .bind(key)
                .fetch_optional(self.db.pool())
                .await
                .map_err(map_sqlx)?;
                let Some((subject_id, existing_hash)) = row else {
                    return Ok(ClaimOutcome::New);
                };
                Ok(decide_conflict(
                    &IdemRow {
                        subject_id,
                        payload_hash: existing_hash,
                        created_at: 0,
                    },
                    payload_hash,
                ))
            })
        }

        fn commit<'a>(
            &'a self,
            scope: &'a str,
            key: &'a str,
            subject_id: &'a str,
        ) -> IdempotencyFuture<'a, ()> {
            Box::pin(async move {
                sqlx::query(
                    "UPDATE messaging_idempotency SET subject_id = $3
                     WHERE scope = $1 AND key = $2",
                )
                .bind(scope)
                .bind(key)
                .bind(subject_id)
                .execute(self.db.pool())
                .await
                .map_err(map_sqlx)?;
                Ok(())
            })
        }

        fn release<'a>(&'a self, scope: &'a str, key: &'a str) -> IdempotencyFuture<'a, ()> {
            Box::pin(async move {
                sqlx::query("DELETE FROM messaging_idempotency WHERE scope = $1 AND key = $2")
                    .bind(scope)
                    .bind(key)
                    .execute(self.db.pool())
                    .await
                    .map_err(map_sqlx)?;
                Ok(())
            })
        }

        fn purge_before<'a>(&'a self, cutoff: u64) -> IdempotencyFuture<'a, u64> {
            Box::pin(async move {
                let result = sqlx::query(
                    "DELETE FROM messaging_idempotency WHERE created_at < $1",
                )
                .bind(cutoff as i64)
                .execute(self.db.pool())
                .await
                .map_err(map_sqlx)?;
                Ok(result.rows_affected())
            })
        }
    }
}

#[cfg(feature = "postgres")]
pub use pg::PgIdempotencyStore;
