use crate::verification_policy::{
    mask_destination, VerificationPolicy, VerificationPolicyStore, VerificationTestInbox,
    VerificationTestMessage,
};
use async_trait::async_trait;
use forge_auth::{AesGcmSecretCipher, SecretCipher};
use forge_data_postgres::PgDatabase;
use forge_module_messaging_api::VerificationChannel;
use sha2::{Digest, Sha256};
use sqlx::Row;
use std::sync::Arc;
use uuid::Uuid;

pub struct PgVerificationPolicyStore {
    db: PgDatabase,
}

impl PgVerificationPolicyStore {
    pub fn new(db: PgDatabase) -> Self {
        Self { db }
    }
}

#[async_trait]
impl VerificationPolicyStore for PgVerificationPolicyStore {
    async fn get(&self, channel: VerificationChannel) -> Result<VerificationPolicy, String> {
        let row = sqlx::query(
            "SELECT test_mode, test_recipients FROM forge_verification_policies WHERE channel = $1",
        )
        .bind(channel.as_str())
        .fetch_optional(self.db.pool())
        .await
        .map_err(|error| error.to_string())?;
        let Some(row) = row else {
            return VerificationPolicy::try_new(channel, false, Vec::new());
        };
        VerificationPolicy::try_new(channel, row.get("test_mode"), row.get("test_recipients"))
    }

    async fn put(&self, policy: VerificationPolicy) -> Result<VerificationPolicy, String> {
        let normalized =
            VerificationPolicy::try_new(policy.channel, policy.test_mode, policy.test_recipients)?;
        sqlx::query(
            r#"INSERT INTO forge_verification_policies
                 (channel, test_mode, test_recipients, updated_at)
               VALUES ($1, $2, $3, NOW())
               ON CONFLICT (channel) DO UPDATE SET
                 test_mode = EXCLUDED.test_mode,
                 test_recipients = EXCLUDED.test_recipients,
                 updated_at = NOW()"#,
        )
        .bind(normalized.channel.as_str())
        .bind(normalized.test_mode)
        .bind(&normalized.test_recipients)
        .execute(self.db.pool())
        .await
        .map_err(|error| error.to_string())?;
        Ok(normalized)
    }
}

pub struct PgVerificationTestInbox {
    db: PgDatabase,
    cipher: Arc<dyn SecretCipher>,
}

impl PgVerificationTestInbox {
    pub fn with_pepper(db: PgDatabase, pepper: &[u8]) -> Result<Self, String> {
        let digest = Sha256::digest(pepper);
        let mut key = [0u8; 32];
        key.copy_from_slice(&digest);
        let cipher: Arc<dyn SecretCipher> =
            Arc::new(AesGcmSecretCipher::new(&key).map_err(|error| error.to_string())?);
        Ok(Self { db, cipher })
    }
}

#[async_trait]
impl VerificationTestInbox for PgVerificationTestInbox {
    async fn create(
        &self,
        challenge_key: &str,
        channel: VerificationChannel,
        destination: &str,
        code: &str,
        expires_in_secs: u64,
        now: u64,
    ) -> Result<String, String> {
        let id = Uuid::new_v4().to_string();
        let ciphertext = self
            .cipher
            .encrypt(code.as_bytes())
            .map_err(|error| error.to_string())?;
        sqlx::query(
            r#"INSERT INTO forge_verification_test_messages
                 (id, challenge_key, channel, destination_masked, code_ciphertext,
                  expires_at, created_at)
               VALUES ($1, $2, $3, $4, $5, to_timestamp($6 + $7), to_timestamp($6))
               ON CONFLICT (challenge_key) DO UPDATE SET
                 id = EXCLUDED.id,
                 channel = EXCLUDED.channel,
                 destination_masked = EXCLUDED.destination_masked,
                 code_ciphertext = EXCLUDED.code_ciphertext,
                 expires_at = EXCLUDED.expires_at,
                 created_at = EXCLUDED.created_at,
                 revealed_at = NULL,
                 revealed_by = NULL"#,
        )
        .bind(&id)
        .bind(challenge_key)
        .bind(channel.as_str())
        .bind(mask_destination(channel, destination))
        .bind(ciphertext)
        .bind(now as i64)
        .bind(expires_in_secs as i64)
        .execute(self.db.pool())
        .await
        .map_err(|error| error.to_string())?;
        Ok(id)
    }

    async fn list(&self, now: u64) -> Result<Vec<VerificationTestMessage>, String> {
        sqlx::query(
            r#"DELETE FROM forge_verification_test_messages WHERE expires_at <= to_timestamp($1)"#,
        )
        .bind(now as i64)
        .execute(self.db.pool())
        .await
        .map_err(|error| error.to_string())?;
        let rows = sqlx::query(
            r#"SELECT id, challenge_key, channel, destination_masked,
                      EXTRACT(EPOCH FROM expires_at)::bigint AS expires_at,
                      EXTRACT(EPOCH FROM created_at)::bigint AS created_at,
                      EXTRACT(EPOCH FROM revealed_at)::bigint AS revealed_at,
                      revealed_by
                 FROM forge_verification_test_messages
                ORDER BY created_at DESC"#,
        )
        .fetch_all(self.db.pool())
        .await
        .map_err(|error| error.to_string())?;
        rows.into_iter()
            .map(|row| {
                let channel = match row.get::<String, _>("channel").as_str() {
                    "email" => VerificationChannel::Email,
                    "sms" => VerificationChannel::Sms,
                    other => return Err(format!("unknown verification channel `{other}`")),
                };
                Ok(VerificationTestMessage {
                    id: row.get("id"),
                    challenge_key: row.get("challenge_key"),
                    channel,
                    destination_masked: row.get("destination_masked"),
                    expires_at: row.get::<i64, _>("expires_at").max(0) as u64,
                    created_at: row.get::<i64, _>("created_at").max(0) as u64,
                    revealed_at: row
                        .get::<Option<i64>, _>("revealed_at")
                        .map(|value| value.max(0) as u64),
                    revealed_by: row.get("revealed_by"),
                })
            })
            .collect()
    }

    async fn reveal(&self, id: &str, now: u64, actor: &str) -> Result<String, String> {
        let mut tx = self
            .db
            .pool()
            .begin()
            .await
            .map_err(|error| error.to_string())?;
        let row = sqlx::query(
            r#"SELECT code_ciphertext, expires_at > to_timestamp($2) AS active
                 FROM forge_verification_test_messages
                WHERE id = $1
                FOR UPDATE"#,
        )
        .bind(id)
        .bind(now as i64)
        .fetch_optional(&mut *tx)
        .await
        .map_err(|error| error.to_string())?
        .ok_or_else(|| "test message not found".to_string())?;
        if !row.get::<bool, _>("active") {
            sqlx::query("DELETE FROM forge_verification_test_messages WHERE id = $1")
                .bind(id)
                .execute(&mut *tx)
                .await
                .map_err(|error| error.to_string())?;
            tx.commit().await.map_err(|error| error.to_string())?;
            return Err("test message expired".into());
        }
        let plaintext = self
            .cipher
            .decrypt(&row.get::<Vec<u8>, _>("code_ciphertext"))
            .map_err(|error| error.to_string())?;
        sqlx::query(
            r#"UPDATE forge_verification_test_messages
                  SET revealed_at = to_timestamp($2), revealed_by = $3
                WHERE id = $1"#,
        )
        .bind(id)
        .bind(now as i64)
        .bind(actor)
        .execute(&mut *tx)
        .await
        .map_err(|error| error.to_string())?;
        tx.commit().await.map_err(|error| error.to_string())?;
        String::from_utf8(plaintext).map_err(|error| error.to_string())
    }

    async fn delete_by_challenge(&self, challenge_key: &str) -> Result<(), String> {
        sqlx::query("DELETE FROM forge_verification_test_messages WHERE challenge_key = $1")
            .bind(challenge_key)
            .execute(self.db.pool())
            .await
            .map_err(|error| error.to_string())?;
        Ok(())
    }
}
