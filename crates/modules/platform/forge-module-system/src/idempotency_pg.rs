//! Postgres-backed idempotency store (product default; survives restarts and
//! is shared across instances).

#![cfg(feature = "postgres")]

use forge_data_postgres::PgDatabase;
use forge_web_axum::{
    Claim, IdempotencyFuture, IdempotencyStore, StoredResponse, COMPLETED_TTL, LEASE,
};

pub const SCHEMA_SQL: &str = "CREATE TABLE IF NOT EXISTS forge_idempotency_keys (
    key TEXT PRIMARY KEY,
    status INT,
    content_type TEXT,
    body BYTEA,
    expires_at BIGINT NOT NULL,
    created_at BIGINT NOT NULL
);";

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

fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// `(status, content_type, body)` of a completed entry.
type StoredRow = (Option<i32>, Option<String>, Option<Vec<u8>>);

impl IdempotencyStore for PgIdempotencyStore {
    fn claim<'a>(&'a self, key: &'a str) -> IdempotencyFuture<'a, Claim> {
        Box::pin(async move {
            let now = unix_now();
            let lease_until = now + LEASE.as_secs() as i64;
            let inserted: Option<(String,)> = sqlx::query_as(
                "INSERT INTO forge_idempotency_keys (key, status, content_type, body, expires_at, created_at)
                 VALUES ($1, NULL, NULL, NULL, $2, $3)
                 ON CONFLICT (key) DO NOTHING
                 RETURNING key",
            )
            .bind(key)
            .bind(lease_until)
            .bind(now)
            .fetch_optional(self.db.pool())
            .await
            .map_err(map_sqlx)?;
            if inserted.is_some() {
                // Opportunistic cleanup keeps the table bounded (no sweeper).
                let _ = sqlx::query("DELETE FROM forge_idempotency_keys WHERE expires_at < $1")
                    .bind(now)
                    .execute(self.db.pool())
                    .await;
                return Ok(Claim::Execute);
            }

            // Take over an expired in-flight lease (crashed request).
            let taken: Option<(String,)> = sqlx::query_as(
                "UPDATE forge_idempotency_keys
                 SET status = NULL, content_type = NULL, body = NULL, expires_at = $2
                 WHERE key = $1 AND expires_at <= $3
                 RETURNING key",
            )
            .bind(key)
            .bind(lease_until)
            .bind(now)
            .fetch_optional(self.db.pool())
            .await
            .map_err(map_sqlx)?;
            if taken.is_some() {
                return Ok(Claim::Execute);
            }

            let row: Option<StoredRow> = sqlx::query_as(
                "SELECT status, content_type, body FROM forge_idempotency_keys WHERE key = $1",
            )
            .bind(key)
            .fetch_optional(self.db.pool())
            .await
            .map_err(map_sqlx)?;
            match row {
                Some((Some(status), content_type, body)) => Ok(Claim::Replay(StoredResponse {
                    status: u16::try_from(status).unwrap_or(200),
                    content_type,
                    body: body.unwrap_or_default(),
                })),
                _ => Ok(Claim::Busy),
            }
        })
    }

    fn complete<'a>(&'a self, key: &'a str, response: StoredResponse) -> IdempotencyFuture<'a, ()> {
        Box::pin(async move {
            let now = unix_now();
            sqlx::query(
                "UPDATE forge_idempotency_keys
                 SET status = $2, content_type = $3, body = $4, expires_at = $5
                 WHERE key = $1",
            )
            .bind(key)
            .bind(response.status as i32)
            .bind(&response.content_type)
            .bind(&response.body)
            .bind(now + COMPLETED_TTL.as_secs() as i64)
            .execute(self.db.pool())
            .await
            .map_err(map_sqlx)?;
            Ok(())
        })
    }

    fn release<'a>(&'a self, key: &'a str) -> IdempotencyFuture<'a, ()> {
        Box::pin(async move {
            sqlx::query("DELETE FROM forge_idempotency_keys WHERE key = $1 AND status IS NULL")
                .bind(key)
                .execute(self.db.pool())
                .await
                .map_err(map_sqlx)?;
            Ok(())
        })
    }
}
