//! Postgres-backed member identity + sessions.

use crate::store::{Member, MemberIdentity, MemberStore};
use crate::verification::{
    ChallengeVerification, IssuedChallenge, VerificationChallengeStore, VerificationChannel,
    VerificationError, VerificationRateLimitStore,
};
use forge_data_postgres::PgDatabase;
use forge_module_messaging_api::VerificationDeliveryMode;
use sha2::{Digest, Sha256};
use sqlx::Row;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use subtle::ConstantTimeEq;
use uuid::Uuid;

use crate::store::{MemberAdmin, MemberLookup, MemberSessions, MemberWrites};

mod pg_lookup;
mod pg_writes;
mod pg_admin;
mod pg_sessions;

impl MemberStore for PgMemberStore {}

fn token_hash(token: &str) -> String {
    hex::encode(Sha256::digest(token.as_bytes()))
}

fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn map_member(r: &sqlx::postgres::PgRow) -> Member {
    Member {
        id: r.get("id"),
        tenant_id: r.get("tenant_id"),
        email: r.get("email"),
        mobile: r.get("mobile"),
        nickname: r.get("nickname"),
        avatar: r.get("avatar"),
        status: r.get("status"),
        last_login_at: r.try_get("last_login_at").ok(),
        test_only: r.get("test_only"),
    }
}

const MEMBER_COLS: &str = "id, tenant_id, email, mobile, nickname, avatar, status, test_only, last_login_at::text AS last_login_at";

pub struct PgMemberStore {
    db: PgDatabase,
}

impl PgMemberStore {
    pub fn new(db: PgDatabase) -> Self {
        Self { db }
    }
}


pub struct PgVerificationChallengeStore {
    db: PgDatabase,
}

impl PgVerificationChallengeStore {
    pub fn new(db: PgDatabase) -> Self {
        Self { db }
    }
}

#[async_trait::async_trait]
impl VerificationChallengeStore for PgVerificationChallengeStore {
    async fn issue(
        &self,
        channel: VerificationChannel,
        destination_key: String,
        code_hash: String,
        mode: VerificationDeliveryMode,
        now: u64,
    ) -> Result<IssuedChallenge, VerificationError> {
        let mut tx = self
            .db
            .pool()
            .begin()
            .await
            .map_err(|error| VerificationError::Store(error.to_string()))?;
        let last_sent: Option<i64> = sqlx::query_scalar(
            r#"SELECT EXTRACT(EPOCH FROM last_sent_at)::bigint
                 FROM forge_verification_challenges
                WHERE channel = $1 AND destination_key = $2
                FOR UPDATE"#,
        )
        .bind(channel.as_str())
        .bind(&destination_key)
        .fetch_optional(&mut *tx)
        .await
        .map_err(|error| VerificationError::Store(error.to_string()))?;
        if last_sent.is_some_and(|last| now < last.max(0) as u64 + 60) {
            return Err(VerificationError::TooSoon);
        }
        let expires_at = now + 300;
        let mode = match mode {
            VerificationDeliveryMode::Live => "live",
            VerificationDeliveryMode::Test => "test",
        };
        sqlx::query(
            r#"INSERT INTO forge_verification_challenges
                 (channel, destination_key, code_hash, attempts, delivery_mode,
                  provider_request_id, last_sent_at, expires_at, created_at)
               VALUES ($1, $2, $3, 0, $4, NULL, to_timestamp($5), to_timestamp($6), NOW())
               ON CONFLICT (channel, destination_key) DO UPDATE SET
                 code_hash = EXCLUDED.code_hash,
                 attempts = 0,
                 delivery_mode = EXCLUDED.delivery_mode,
                 provider_request_id = NULL,
                 last_sent_at = EXCLUDED.last_sent_at,
                 expires_at = EXCLUDED.expires_at,
                 created_at = NOW()"#,
        )
        .bind(channel.as_str())
        .bind(&destination_key)
        .bind(&code_hash)
        .bind(mode)
        .bind(now as i64)
        .bind(expires_at as i64)
        .execute(&mut *tx)
        .await
        .map_err(|error| VerificationError::Store(error.to_string()))?;
        tx.commit()
            .await
            .map_err(|error| VerificationError::Store(error.to_string()))?;
        Ok(IssuedChallenge {
            mode: match mode {
                "test" => VerificationDeliveryMode::Test,
                _ => VerificationDeliveryMode::Live,
            },
            expires_at,
        })
    }

    async fn record_provider_request_id(
        &self,
        channel: VerificationChannel,
        destination_key: &str,
        request_id: &str,
    ) -> Result<(), VerificationError> {
        let updated = sqlx::query(
            r#"UPDATE forge_verification_challenges
                  SET provider_request_id = $3
                WHERE channel = $1 AND destination_key = $2"#,
        )
        .bind(channel.as_str())
        .bind(destination_key)
        .bind(request_id)
        .execute(self.db.pool())
        .await
        .map_err(|error| VerificationError::Store(error.to_string()))?
        .rows_affected();
        if updated == 0 {
            return Err(VerificationError::Store("challenge not found".into()));
        }
        Ok(())
    }

    async fn verify_and_consume(
        &self,
        channel: VerificationChannel,
        destination_key: &str,
        candidate_code_hash: &str,
        now: u64,
    ) -> Result<ChallengeVerification, VerificationError> {
        let mut tx = self
            .db
            .pool()
            .begin()
            .await
            .map_err(|error| VerificationError::Store(error.to_string()))?;
        let row = sqlx::query(
            r#"SELECT code_hash, attempts, delivery_mode,
                      expires_at > to_timestamp($3) AS active
                 FROM forge_verification_challenges
                WHERE channel = $1 AND destination_key = $2
                FOR UPDATE"#,
        )
        .bind(channel.as_str())
        .bind(destination_key)
        .bind(now as i64)
        .fetch_optional(&mut *tx)
        .await
        .map_err(|error| VerificationError::Store(error.to_string()))?;
        let Some(row) = row else {
            tx.commit()
                .await
                .map_err(|error| VerificationError::Store(error.to_string()))?;
            return Ok(ChallengeVerification::NotFound);
        };
        let active: bool = row.get("active");
        if !active {
            sqlx::query(
                "DELETE FROM forge_verification_challenges WHERE channel = $1 AND destination_key = $2",
            )
            .bind(channel.as_str())
            .bind(destination_key)
            .execute(&mut *tx)
            .await
            .map_err(|error| VerificationError::Store(error.to_string()))?;
            tx.commit()
                .await
                .map_err(|error| VerificationError::Store(error.to_string()))?;
            return Ok(ChallengeVerification::NotFound);
        }
        let stored_hash: String = row.get("code_hash");
        if stored_hash
            .as_bytes()
            .ct_eq(candidate_code_hash.as_bytes())
            .into()
        {
            sqlx::query(
                "DELETE FROM forge_verification_challenges WHERE channel = $1 AND destination_key = $2",
            )
            .bind(channel.as_str())
            .bind(destination_key)
            .execute(&mut *tx)
            .await
            .map_err(|error| VerificationError::Store(error.to_string()))?;
            tx.commit()
                .await
                .map_err(|error| VerificationError::Store(error.to_string()))?;
            let mode = match row.get::<String, _>("delivery_mode").as_str() {
                "test" => VerificationDeliveryMode::Test,
                _ => VerificationDeliveryMode::Live,
            };
            return Ok(ChallengeVerification::Verified { mode });
        }
        let attempts = row.get::<i16, _>("attempts").saturating_add(1);
        if attempts >= 5 {
            sqlx::query(
                "DELETE FROM forge_verification_challenges WHERE channel = $1 AND destination_key = $2",
            )
            .bind(channel.as_str())
            .bind(destination_key)
            .execute(&mut *tx)
            .await
            .map_err(|error| VerificationError::Store(error.to_string()))?;
            tx.commit()
                .await
                .map_err(|error| VerificationError::Store(error.to_string()))?;
            return Ok(ChallengeVerification::NotFound);
        }
        sqlx::query(
            r#"UPDATE forge_verification_challenges
                  SET attempts = $3
                WHERE channel = $1 AND destination_key = $2"#,
        )
        .bind(channel.as_str())
        .bind(destination_key)
        .bind(attempts)
        .execute(&mut *tx)
        .await
        .map_err(|error| VerificationError::Store(error.to_string()))?;
        tx.commit()
            .await
            .map_err(|error| VerificationError::Store(error.to_string()))?;
        Ok(ChallengeVerification::Invalid {
            remaining_attempts: 5 - attempts as u8,
        })
    }

    async fn delete(
        &self,
        channel: VerificationChannel,
        destination_key: &str,
    ) -> Result<(), VerificationError> {
        sqlx::query(
            "DELETE FROM forge_verification_challenges WHERE channel = $1 AND destination_key = $2",
        )
        .bind(channel.as_str())
        .bind(destination_key)
        .execute(self.db.pool())
        .await
        .map_err(|error| VerificationError::Store(error.to_string()))?;
        Ok(())
    }
}

pub struct PgVerificationRateLimitStore {
    db: PgDatabase,
}

impl PgVerificationRateLimitStore {
    pub fn new(db: PgDatabase) -> Self {
        Self { db }
    }
}

#[async_trait::async_trait]
impl VerificationRateLimitStore for PgVerificationRateLimitStore {
    async fn hit(
        &self,
        scope_key: &str,
        max: usize,
        window_secs: u64,
        now: u64,
    ) -> Result<(), VerificationError> {
        let count: i32 = sqlx::query_scalar(
            r#"INSERT INTO forge_verification_rate_limits
                 (scope_key, window_started_at, count, updated_at)
               VALUES ($1, to_timestamp($3), 1, NOW())
               ON CONFLICT (scope_key) DO UPDATE SET
                 count = CASE
                   WHEN to_timestamp($3) >=
                        forge_verification_rate_limits.window_started_at +
                        make_interval(secs => $2::double precision)
                   THEN 1
                   ELSE forge_verification_rate_limits.count + 1
                 END,
                 window_started_at = CASE
                   WHEN to_timestamp($3) >=
                        forge_verification_rate_limits.window_started_at +
                        make_interval(secs => $2::double precision)
                   THEN to_timestamp($3)
                   ELSE forge_verification_rate_limits.window_started_at
                 END,
                 updated_at = NOW()
               RETURNING count"#,
        )
        .bind(scope_key)
        .bind(window_secs as f64)
        .bind(now as i64)
        .fetch_one(self.db.pool())
        .await
        .map_err(|error| VerificationError::Store(error.to_string()))?;
        if count as usize > max {
            return Err(VerificationError::RateLimited(format!(
                "max {max} per {window_secs}s"
            )));
        }
        Ok(())
    }
}
