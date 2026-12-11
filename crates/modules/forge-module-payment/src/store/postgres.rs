use super::{
    AttemptTransition, CreateAttemptResult, CreateNotificationResult, PaymentHealth, PaymentStore,
};
use crate::model::{
    PaymentAttemptRecord, PaymentBindingRecord, PaymentMethodRecord, PaymentNotificationRecord,
    PaymentRefundRecord,
};
use forge_data_postgres::PgDatabase;
use forge_events::EventEnvelope;
use forge_module_integrations_api::ProviderKey;
use forge_module_payment_api::{
    PaymentAction, PaymentAttemptId, PaymentAttemptStatus, PaymentBindingId, PaymentMethodId,
    PaymentNotificationId, PaymentNotificationStatus, PaymentRefundId, PaymentRefundStatus,
    PaymentScene,
};
use serde_json::Value;
use sqlx::postgres::PgRow;
use sqlx::Row;

pub struct PgPaymentStore {
    db: PgDatabase,
}

impl PgPaymentStore {
    pub fn new(db: PgDatabase) -> Self {
        Self { db }
    }
}

fn map_error(error: sqlx::Error) -> String {
    error.to_string()
}

async fn insert_outbox_event(
    tx: &mut sqlx::PgConnection,
    event: &EventEnvelope,
) -> Result<(), String> {
    sqlx::query(
        r#"INSERT INTO forge_outbox
             (id, name, version, occurred_at_ms, actor, trace_context,
              payload, attempt, status)
           VALUES ($1,$2,$3,$4,$5,$6,$7,$8,'pending')
           ON CONFLICT (id) DO NOTHING"#,
    )
    .bind(&event.id)
    .bind(&event.name)
    .bind(event.version as i32)
    .bind(event.occurred_at_ms as i64)
    .bind(&event.actor)
    .bind(serde_json::to_value(&event.trace_context).map_err(|error| error.to_string())?)
    .bind(&event.payload)
    .bind(event.attempt as i32)
    .execute(&mut *tx)
    .await
    .map_err(map_error)?;
    Ok(())
}

fn attempt_from_row(row: PgRow) -> Result<PaymentAttemptRecord, String> {
    Ok(PaymentAttemptRecord {
        id: PaymentAttemptId::new(row.try_get::<String, _>("id").map_err(map_error)?),
        tenant_id: row.try_get("tenant_id").map_err(map_error)?,
        method_id: PaymentMethodId::new(row.try_get::<String, _>("method_id").map_err(map_error)?),
        provider: ProviderKey::parse(row.try_get::<String, _>("provider").map_err(map_error)?)
            .map_err(|error| error.to_string())?,
        scene: PaymentScene::parse(&row.try_get::<String, _>("scene").map_err(map_error)?)
            .map_err(|error| error.to_string())?,
        binding_id: PaymentBindingId::new(
            row.try_get::<String, _>("binding_id").map_err(map_error)?,
        ),
        application_id: row.try_get("application_id").map_err(map_error)?,
        merchant_credential_id: row.try_get("merchant_credential_id").map_err(map_error)?,
        merchant_key_version_id: row.try_get("merchant_key_version_id").map_err(map_error)?,
        config_version: row.try_get::<i64, _>("config_version").map_err(map_error)? as u64,
        source: row.try_get("source").map_err(map_error)?,
        payable_id: row.try_get("payable_id").map_err(map_error)?,
        out_trade_no: row.try_get("out_trade_no").map_err(map_error)?,
        amount_minor: row.try_get("amount_minor").map_err(map_error)?,
        currency: row.try_get("currency").map_err(map_error)?,
        status: PaymentAttemptStatus::parse(
            &row.try_get::<String, _>("status").map_err(map_error)?,
        )
        .map_err(|error| error.to_string())?,
        idempotency_key: row.try_get("idempotency_key").map_err(map_error)?,
        request_sha256: row.try_get("request_sha256").map_err(map_error)?,
        provider_trade_no: row.try_get("provider_trade_no").map_err(map_error)?,
        client_action_json: row.try_get("client_action_json").map_err(map_error)?,
        failure_code: row.try_get("failure_code").map_err(map_error)?,
        failure_message: row.try_get("failure_message").map_err(map_error)?,
        expires_at_unix: row
            .try_get::<Option<i64>, _>("expires_at_unix")
            .map_err(map_error)?
            .map(|value| value.max(0) as u64),
        paid_at_unix: row
            .try_get::<Option<i64>, _>("paid_at_unix")
            .map_err(map_error)?
            .map(|value| value.max(0) as u64),
        created_at_unix: row
            .try_get::<i64, _>("created_at_unix")
            .map_err(map_error)?
            .max(0) as u64,
        updated_at_unix: row
            .try_get::<i64, _>("updated_at_unix")
            .map_err(map_error)?
            .max(0) as u64,
    })
}

const ATTEMPT_SELECT: &str = r#"
SELECT id, tenant_id, method_id, provider, scene, binding_id, application_id,
       merchant_credential_id, merchant_key_version_id, config_version, source,
       payable_id, out_trade_no, amount_minor, currency, status, idempotency_key,
       request_sha256, provider_trade_no, client_action_json, failure_code,
       failure_message,
       CASE WHEN expires_at IS NULL THEN NULL
            ELSE EXTRACT(EPOCH FROM expires_at)::bigint END AS expires_at_unix,
       CASE WHEN paid_at IS NULL THEN NULL
            ELSE EXTRACT(EPOCH FROM paid_at)::bigint END AS paid_at_unix,
       EXTRACT(EPOCH FROM created_at)::bigint AS created_at_unix,
       EXTRACT(EPOCH FROM updated_at)::bigint AS updated_at_unix
  FROM payment_attempts
"#;

fn notification_from_row(row: PgRow) -> Result<PaymentNotificationRecord, String> {
    Ok(PaymentNotificationRecord {
        id: PaymentNotificationId::new(row.try_get::<String, _>("id").map_err(map_error)?),
        tenant_id: row.try_get("tenant_id").map_err(map_error)?,
        binding_id: PaymentBindingId::new(
            row.try_get::<String, _>("binding_id").map_err(map_error)?,
        ),
        attempt_id: row
            .try_get::<Option<String>, _>("attempt_id")
            .map_err(map_error)?
            .map(PaymentAttemptId::new),
        provider_event_id: row.try_get("provider_event_id").map_err(map_error)?,
        event_type: row.try_get("event_type").map_err(map_error)?,
        payload_sha256: row.try_get("payload_sha256").map_err(map_error)?,
        sanitized_payload_json: row.try_get("sanitized_payload_json").map_err(map_error)?,
        status: PaymentNotificationStatus::parse(
            &row.try_get::<String, _>("status").map_err(map_error)?,
        )
        .map_err(|error| error.to_string())?,
        error_code: row.try_get("error_code").map_err(map_error)?,
        error_message: row.try_get("error_message").map_err(map_error)?,
        verified_at_unix: row
            .try_get::<Option<i64>, _>("verified_at_unix")
            .map_err(map_error)?
            .map(|value| value.max(0) as u64),
        processed_at_unix: row
            .try_get::<Option<i64>, _>("processed_at_unix")
            .map_err(map_error)?
            .map(|value| value.max(0) as u64),
        created_at_unix: row
            .try_get::<i64, _>("created_at_unix")
            .map_err(map_error)?
            .max(0) as u64,
    })
}

const NOTIFICATION_SELECT: &str = r#"
SELECT id, tenant_id, binding_id, attempt_id, provider_event_id, event_type,
       payload_sha256, sanitized_payload_json, status, error_code, error_message,
       CASE WHEN verified_at IS NULL THEN NULL
            ELSE EXTRACT(EPOCH FROM verified_at)::bigint END AS verified_at_unix,
       CASE WHEN processed_at IS NULL THEN NULL
            ELSE EXTRACT(EPOCH FROM processed_at)::bigint END AS processed_at_unix,
       EXTRACT(EPOCH FROM created_at)::bigint AS created_at_unix
  FROM payment_notifications
"#;

fn refund_from_row(row: PgRow) -> Result<PaymentRefundRecord, String> {
    Ok(PaymentRefundRecord {
        id: PaymentRefundId::new(row.try_get::<String, _>("id").map_err(map_error)?),
        tenant_id: row.try_get("tenant_id").map_err(map_error)?,
        attempt_id: PaymentAttemptId::new(
            row.try_get::<String, _>("attempt_id").map_err(map_error)?,
        ),
        out_refund_no: row.try_get("out_refund_no").map_err(map_error)?,
        amount_minor: row.try_get("amount_minor").map_err(map_error)?,
        currency: row.try_get("currency").map_err(map_error)?,
        status: PaymentRefundStatus::parse(&row.try_get::<String, _>("status").map_err(map_error)?)
            .map_err(|error| error.to_string())?,
        provider_refund_id: row.try_get("provider_refund_id").map_err(map_error)?,
        idempotency_key: row.try_get("idempotency_key").map_err(map_error)?,
        request_sha256: row.try_get("request_sha256").map_err(map_error)?,
        failure_code: row.try_get("failure_code").map_err(map_error)?,
        failure_message: row.try_get("failure_message").map_err(map_error)?,
        created_at_unix: row
            .try_get::<i64, _>("created_at_unix")
            .map_err(map_error)?
            .max(0) as u64,
        updated_at_unix: row
            .try_get::<i64, _>("updated_at_unix")
            .map_err(map_error)?
            .max(0) as u64,
    })
}

const REFUND_SELECT: &str = r#"
SELECT id, tenant_id, attempt_id, out_refund_no, amount_minor, currency, status,
       provider_refund_id, idempotency_key, request_sha256, failure_code,
       failure_message,
       EXTRACT(EPOCH FROM created_at)::bigint AS created_at_unix,
       EXTRACT(EPOCH FROM updated_at)::bigint AS updated_at_unix
  FROM payment_refunds
"#;

#[async_trait::async_trait]
impl PaymentStore for PgPaymentStore {
    async fn upsert_binding(&self, binding: PaymentBindingRecord) -> Result<(), String> {
        let result = sqlx::query(
            r#"INSERT INTO payment_bindings
                 (id, public_id, tenant_id, application_id, merchant_credential_id, enabled)
               VALUES ($1,$2,$3,$4,$5,$6)
               ON CONFLICT (id) DO UPDATE SET
                 public_id = EXCLUDED.public_id,
                 tenant_id = EXCLUDED.tenant_id,
                 application_id = EXCLUDED.application_id,
                 merchant_credential_id = EXCLUDED.merchant_credential_id,
                 enabled = EXCLUDED.enabled,
                 updated_at = NOW()
               WHERE payment_bindings.tenant_id = EXCLUDED.tenant_id"#,
        )
        .bind(binding.id.as_str())
        .bind(&binding.public_id)
        .bind(&binding.tenant_id)
        .bind(&binding.application_id)
        .bind(&binding.merchant_credential_id)
        .bind(binding.enabled)
        .execute(self.db.pool())
        .await
        .map_err(map_error)?;
        if result.rows_affected() == 0 {
            return Err("PAYMENT_TENANT_CONFLICT: binding id belongs to another tenant".into());
        }
        Ok(())
    }

    async fn list_bindings(&self, tenant_id: &str) -> Result<Vec<PaymentBindingRecord>, String> {
        let rows = sqlx::query(
            r#"SELECT id, public_id, tenant_id, application_id, merchant_credential_id, enabled
                 FROM payment_bindings WHERE tenant_id = $1 ORDER BY public_id"#,
        )
        .bind(tenant_id)
        .fetch_all(self.db.pool())
        .await
        .map_err(map_error)?;
        rows.into_iter()
            .map(|row| {
                Ok(PaymentBindingRecord {
                    id: PaymentBindingId::new(row.try_get::<String, _>("id").map_err(map_error)?),
                    public_id: row.try_get("public_id").map_err(map_error)?,
                    tenant_id: row.try_get("tenant_id").map_err(map_error)?,
                    application_id: row.try_get("application_id").map_err(map_error)?,
                    merchant_credential_id: row
                        .try_get("merchant_credential_id")
                        .map_err(map_error)?,
                    enabled: row.try_get("enabled").map_err(map_error)?,
                })
            })
            .collect()
    }

    async fn list_tenant_ids(&self) -> Result<Vec<String>, String> {
        let rows = sqlx::query(
            r#"SELECT DISTINCT tenant_id
                 FROM payment_bindings
                ORDER BY tenant_id"#,
        )
        .fetch_all(self.db.pool())
        .await
        .map_err(map_error)?;
        rows.into_iter()
            .map(|row| row.try_get::<String, _>("tenant_id").map_err(map_error))
            .collect()
    }

    async fn upsert_method(&self, method: PaymentMethodRecord) -> Result<(), String> {
        let result = sqlx::query(
            r#"INSERT INTO payment_methods
                 (id, tenant_id, binding_id, provider, scene, display_name,
                  allowed_return_urls, enabled, config_version)
               VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9)
               ON CONFLICT (id) DO UPDATE SET
                 tenant_id = EXCLUDED.tenant_id,
                 binding_id = EXCLUDED.binding_id,
                 provider = EXCLUDED.provider,
                 scene = EXCLUDED.scene,
                 display_name = EXCLUDED.display_name,
                 allowed_return_urls = EXCLUDED.allowed_return_urls,
                 enabled = EXCLUDED.enabled,
                 config_version = EXCLUDED.config_version,
                 updated_at = NOW()
               WHERE payment_methods.tenant_id = EXCLUDED.tenant_id"#,
        )
        .bind(method.id.as_str())
        .bind(&method.tenant_id)
        .bind(method.binding_id.as_str())
        .bind(method.provider.as_str())
        .bind(method.scene.as_str())
        .bind(&method.display_name)
        .bind(serde_json::json!(method.allowed_return_urls))
        .bind(method.enabled)
        .bind(method.config_version as i64)
        .execute(self.db.pool())
        .await
        .map_err(map_error)?;
        if result.rows_affected() == 0 {
            return Err("PAYMENT_TENANT_CONFLICT: method id belongs to another tenant".into());
        }
        Ok(())
    }

    async fn get_method(
        &self,
        tenant_id: &str,
        method_id: &PaymentMethodId,
    ) -> Result<Option<PaymentMethodRecord>, String> {
        let row = sqlx::query(
            r#"SELECT id, tenant_id, binding_id, provider, scene, display_name,
                      allowed_return_urls, enabled, config_version
                 FROM payment_methods WHERE tenant_id = $1 AND id = $2"#,
        )
        .bind(tenant_id)
        .bind(method_id.as_str())
        .fetch_optional(self.db.pool())
        .await
        .map_err(map_error)?;
        row.map(|row| {
            let urls: Value = row.try_get("allowed_return_urls").map_err(map_error)?;
            Ok(PaymentMethodRecord {
                id: PaymentMethodId::new(row.try_get::<String, _>("id").map_err(map_error)?),
                tenant_id: row.try_get("tenant_id").map_err(map_error)?,
                binding_id: PaymentBindingId::new(
                    row.try_get::<String, _>("binding_id").map_err(map_error)?,
                ),
                provider: ProviderKey::parse(
                    row.try_get::<String, _>("provider").map_err(map_error)?,
                )
                .map_err(|error| error.to_string())?,
                scene: PaymentScene::parse(&row.try_get::<String, _>("scene").map_err(map_error)?)
                    .map_err(|error| error.to_string())?,
                display_name: row.try_get("display_name").map_err(map_error)?,
                allowed_return_urls: serde_json::from_value(urls)
                    .map_err(|error| error.to_string())?,
                enabled: row.try_get("enabled").map_err(map_error)?,
                config_version: row.try_get::<i64, _>("config_version").map_err(map_error)? as u64,
            })
        })
        .transpose()
    }

    async fn list_methods(&self, tenant_id: &str) -> Result<Vec<PaymentMethodRecord>, String> {
        let rows = sqlx::query(
            r#"SELECT id, tenant_id, binding_id, provider, scene, display_name,
                      allowed_return_urls, enabled, config_version
                 FROM payment_methods
                WHERE tenant_id = $1
                ORDER BY display_name, id"#,
        )
        .bind(tenant_id)
        .fetch_all(self.db.pool())
        .await
        .map_err(map_error)?;
        rows.into_iter()
            .map(|row| {
                let urls: Value = row.try_get("allowed_return_urls").map_err(map_error)?;
                Ok(PaymentMethodRecord {
                    id: PaymentMethodId::new(row.try_get::<String, _>("id").map_err(map_error)?),
                    tenant_id: row.try_get("tenant_id").map_err(map_error)?,
                    binding_id: PaymentBindingId::new(
                        row.try_get::<String, _>("binding_id").map_err(map_error)?,
                    ),
                    provider: ProviderKey::parse(
                        row.try_get::<String, _>("provider").map_err(map_error)?,
                    )
                    .map_err(|error| error.to_string())?,
                    scene: PaymentScene::parse(
                        &row.try_get::<String, _>("scene").map_err(map_error)?,
                    )
                    .map_err(|error| error.to_string())?,
                    display_name: row.try_get("display_name").map_err(map_error)?,
                    allowed_return_urls: serde_json::from_value(urls)
                        .map_err(|error| error.to_string())?,
                    enabled: row.try_get("enabled").map_err(map_error)?,
                    config_version: row.try_get::<i64, _>("config_version").map_err(map_error)?
                        as u64,
                })
            })
            .collect()
    }

    async fn get_binding_by_public_id(
        &self,
        public_id: &str,
    ) -> Result<Option<PaymentBindingRecord>, String> {
        let row = sqlx::query(
            r#"SELECT id, public_id, tenant_id, application_id, merchant_credential_id, enabled
                 FROM payment_bindings WHERE public_id = $1"#,
        )
        .bind(public_id)
        .fetch_optional(self.db.pool())
        .await
        .map_err(map_error)?;
        row.map(|row| {
            Ok(PaymentBindingRecord {
                id: PaymentBindingId::new(row.try_get::<String, _>("id").map_err(map_error)?),
                public_id: row.try_get("public_id").map_err(map_error)?,
                tenant_id: row.try_get("tenant_id").map_err(map_error)?,
                application_id: row.try_get("application_id").map_err(map_error)?,
                merchant_credential_id: row.try_get("merchant_credential_id").map_err(map_error)?,
                enabled: row.try_get("enabled").map_err(map_error)?,
            })
        })
        .transpose()
    }

    async fn get_binding(
        &self,
        tenant_id: &str,
        binding_id: &PaymentBindingId,
    ) -> Result<Option<PaymentBindingRecord>, String> {
        let row = sqlx::query(
            r#"SELECT id, public_id, tenant_id, application_id, merchant_credential_id, enabled
                 FROM payment_bindings WHERE tenant_id = $1 AND id = $2"#,
        )
        .bind(tenant_id)
        .bind(binding_id.as_str())
        .fetch_optional(self.db.pool())
        .await
        .map_err(map_error)?;
        row.map(|row| {
            Ok(PaymentBindingRecord {
                id: PaymentBindingId::new(row.try_get::<String, _>("id").map_err(map_error)?),
                public_id: row.try_get("public_id").map_err(map_error)?,
                tenant_id: row.try_get("tenant_id").map_err(map_error)?,
                application_id: row.try_get("application_id").map_err(map_error)?,
                merchant_credential_id: row.try_get("merchant_credential_id").map_err(map_error)?,
                enabled: row.try_get("enabled").map_err(map_error)?,
            })
        })
        .transpose()
    }

    async fn create_attempt(
        &self,
        attempt: PaymentAttemptRecord,
    ) -> Result<CreateAttemptResult, String> {
        let inserted = sqlx::query(
            r#"INSERT INTO payment_attempts
                 (id, tenant_id, method_id, provider, scene, binding_id,
                  application_id, merchant_credential_id, merchant_key_version_id,
                  config_version, source, payable_id, out_trade_no, amount_minor,
                  currency, status, idempotency_key, request_sha256,
                  client_action_json, expires_at, created_at, updated_at)
               VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,
                       $17,$18,$19,
                       CASE WHEN $20::bigint IS NULL THEN NULL
                            ELSE to_timestamp($20) END,
                       to_timestamp($21),to_timestamp($21))
               ON CONFLICT DO NOTHING"#,
        )
        .bind(attempt.id.as_str())
        .bind(&attempt.tenant_id)
        .bind(attempt.method_id.as_str())
        .bind(attempt.provider.as_str())
        .bind(attempt.scene.as_str())
        .bind(attempt.binding_id.as_str())
        .bind(&attempt.application_id)
        .bind(&attempt.merchant_credential_id)
        .bind(&attempt.merchant_key_version_id)
        .bind(attempt.config_version as i64)
        .bind(&attempt.source)
        .bind(&attempt.payable_id)
        .bind(&attempt.out_trade_no)
        .bind(attempt.amount_minor)
        .bind(&attempt.currency)
        .bind(attempt.status.as_str())
        .bind(&attempt.idempotency_key)
        .bind(&attempt.request_sha256)
        .bind(&attempt.client_action_json)
        .bind(attempt.expires_at_unix.map(|value| value as i64))
        .bind(attempt.created_at_unix as i64)
        .execute(self.db.pool())
        .await
        .map_err(map_error)?
        .rows_affected()
            > 0;
        if inserted {
            return Ok(CreateAttemptResult::Created(attempt));
        }
        // Idempotent replay for the same (payable, idempotency key).
        let query = format!(
            "{ATTEMPT_SELECT} WHERE tenant_id = $1 AND source = $2 \
             AND payable_id = $3 AND idempotency_key = $4"
        );
        let row = sqlx::query(&query)
            .bind(&attempt.tenant_id)
            .bind(&attempt.source)
            .bind(&attempt.payable_id)
            .bind(&attempt.idempotency_key)
            .fetch_optional(self.db.pool())
            .await
            .map_err(map_error)?;
        if let Some(row) = row {
            let existing = attempt_from_row(row)?;
            if existing.request_sha256 != attempt.request_sha256 {
                return Err("PAYMENT_IDEMPOTENCY_CONFLICT: request differs".into());
            }
            return Ok(CreateAttemptResult::Existing(existing));
        }
        // A different idempotency key for a payable that already has a live
        // attempt reuses that attempt (backed by the partial unique index).
        let query = format!(
            "{ATTEMPT_SELECT} WHERE tenant_id = $1 AND source = $2 AND payable_id = $3 \
             AND status IN ('created', 'submitting', 'pending', 'unknown') \
             ORDER BY created_at DESC LIMIT 1"
        );
        let row = sqlx::query(&query)
            .bind(&attempt.tenant_id)
            .bind(&attempt.source)
            .bind(&attempt.payable_id)
            .fetch_optional(self.db.pool())
            .await
            .map_err(map_error)?;
        if let Some(row) = row {
            return Ok(CreateAttemptResult::Existing(attempt_from_row(row)?));
        }
        Err("PAYMENT_ATTEMPT_CONFLICT: conflicting attempt was not found".into())
    }

    async fn get_attempt(
        &self,
        tenant_id: &str,
        attempt_id: &PaymentAttemptId,
    ) -> Result<Option<PaymentAttemptRecord>, String> {
        let query = format!("{ATTEMPT_SELECT} WHERE tenant_id = $1 AND id = $2");
        let row = sqlx::query(&query)
            .bind(tenant_id)
            .bind(attempt_id.as_str())
            .fetch_optional(self.db.pool())
            .await
            .map_err(map_error)?;
        row.map(attempt_from_row).transpose()
    }

    async fn list_attempts(
        &self,
        tenant_id: &str,
        offset: u64,
        limit: u64,
    ) -> Result<(Vec<PaymentAttemptRecord>, u64), String> {
        let (total,): (i64,) =
            sqlx::query_as("SELECT COUNT(*) FROM payment_attempts WHERE tenant_id = $1")
                .bind(tenant_id)
                .fetch_one(self.db.pool())
                .await
                .map_err(map_error)?;
        let query = format!(
            "{ATTEMPT_SELECT} WHERE tenant_id = $1 ORDER BY created_at DESC LIMIT $2 OFFSET $3"
        );
        let rows = sqlx::query(&query)
            .bind(tenant_id)
            .bind(limit as i64)
            .bind(offset as i64)
            .fetch_all(self.db.pool())
            .await
            .map_err(map_error)?;
        Ok((
            rows.into_iter()
                .map(attempt_from_row)
                .collect::<Result<Vec<_>, _>>()?,
            total.max(0) as u64,
        ))
    }

    async fn list_stale_submitting_attempts(
        &self,
        cutoff_unix: u64,
        limit: u64,
    ) -> Result<Vec<PaymentAttemptRecord>, String> {
        let query = format!(
            "{ATTEMPT_SELECT} WHERE status IN ('submitting', 'unknown') \
             AND updated_at <= to_timestamp($1) \
             ORDER BY updated_at, id LIMIT $2"
        );
        let rows = sqlx::query(&query)
            .bind(cutoff_unix as i64)
            .bind(limit as i64)
            .fetch_all(self.db.pool())
            .await
            .map_err(map_error)?;
        rows.into_iter().map(attempt_from_row).collect()
    }

    async fn list_expirable_attempts(
        &self,
        cutoff_unix: u64,
        limit: u64,
    ) -> Result<Vec<PaymentAttemptRecord>, String> {
        let query = format!(
            "{ATTEMPT_SELECT} WHERE status IN ('submitting','pending','unknown') \
             AND expires_at IS NOT NULL \
             AND expires_at <= to_timestamp($1) \
             ORDER BY expires_at, id LIMIT $2"
        );
        let rows = sqlx::query(&query)
            .bind(cutoff_unix as i64)
            .bind(limit as i64)
            .fetch_all(self.db.pool())
            .await
            .map_err(map_error)?;
        rows.into_iter().map(attempt_from_row).collect()
    }

    async fn get_attempt_by_out_trade_no(
        &self,
        tenant_id: &str,
        out_trade_no: &str,
    ) -> Result<Option<PaymentAttemptRecord>, String> {
        let query = format!("{ATTEMPT_SELECT} WHERE tenant_id = $1 AND out_trade_no = $2");
        let row = sqlx::query(&query)
            .bind(tenant_id)
            .bind(out_trade_no)
            .fetch_optional(self.db.pool())
            .await
            .map_err(map_error)?;
        row.map(attempt_from_row).transpose()
    }

    async fn get_attempt_by_idempotency(
        &self,
        tenant_id: &str,
        source: &str,
        payable_id: &str,
        idempotency_key: &str,
    ) -> Result<Option<PaymentAttemptRecord>, String> {
        let query = format!(
            "{ATTEMPT_SELECT} WHERE tenant_id = $1 AND source = $2 \
             AND payable_id = $3 AND idempotency_key = $4"
        );
        let row = sqlx::query(&query)
            .bind(tenant_id)
            .bind(source)
            .bind(payable_id)
            .bind(idempotency_key)
            .fetch_optional(self.db.pool())
            .await
            .map_err(map_error)?;
        row.map(attempt_from_row).transpose()
    }

    async fn find_attempt_by_payable(
        &self,
        tenant_id: &str,
        source: &str,
        payable_id: &str,
    ) -> Result<Option<PaymentAttemptRecord>, String> {
        let query = format!(
            "{ATTEMPT_SELECT} WHERE tenant_id = $1 AND source = $2 AND payable_id = $3 \
             ORDER BY created_at DESC LIMIT 1"
        );
        let row = sqlx::query(&query)
            .bind(tenant_id)
            .bind(source)
            .bind(payable_id)
            .fetch_optional(self.db.pool())
            .await
            .map_err(map_error)?;
        row.map(attempt_from_row).transpose()
    }

    async fn transition_attempt(
        &self,
        tenant_id: &str,
        attempt_id: &PaymentAttemptId,
        expected: PaymentAttemptStatus,
        next: PaymentAttemptStatus,
        updated_at_unix: u64,
    ) -> Result<PaymentAttemptRecord, String> {
        let result = sqlx::query(
            "UPDATE payment_attempts
                SET status = $3, updated_at = to_timestamp($4)
              WHERE tenant_id = $1 AND id = $2 AND status = $5",
        )
        .bind(tenant_id)
        .bind(attempt_id.as_str())
        .bind(next.as_str())
        .bind(updated_at_unix as i64)
        .bind(expected.as_str())
        .execute(self.db.pool())
        .await
        .map_err(map_error)?;
        if result.rows_affected() == 0 {
            return Err("PAYMENT_STATE_CONFLICT: expected state did not match".into());
        }
        self.get_attempt(tenant_id, attempt_id)
            .await?
            .ok_or_else(|| "PAYMENT_NOT_FOUND: updated attempt vanished".into())
    }

    async fn terminate_attempt(
        &self,
        tenant_id: &str,
        attempt_id: &PaymentAttemptId,
        expected: PaymentAttemptStatus,
        next: PaymentAttemptStatus,
        failure_code: Option<&str>,
        failure_message: Option<&str>,
        updated_at_unix: u64,
    ) -> Result<PaymentAttemptRecord, String> {
        let result = sqlx::query(
            "UPDATE payment_attempts
                SET status = $3,
                    failure_code = $4,
                    failure_message = $5,
                    updated_at = to_timestamp($6)
              WHERE tenant_id = $1 AND id = $2 AND status = $7",
        )
        .bind(tenant_id)
        .bind(attempt_id.as_str())
        .bind(next.as_str())
        .bind(failure_code)
        .bind(failure_message)
        .bind(updated_at_unix as i64)
        .bind(expected.as_str())
        .execute(self.db.pool())
        .await
        .map_err(map_error)?;
        if result.rows_affected() == 0 {
            return Err("PAYMENT_STATE_CONFLICT: expected state did not match".into());
        }
        self.get_attempt(tenant_id, attempt_id)
            .await?
            .ok_or_else(|| "PAYMENT_NOT_FOUND: updated attempt vanished".into())
    }

    async fn settle_attempt_from_query(
        &self,
        tenant_id: &str,
        transition: AttemptTransition,
        provider_trade_no: &str,
        settlement_event: EventEnvelope,
        enqueue_event: EventEnvelope,
    ) -> Result<PaymentAttemptRecord, String> {
        let mut tx = self.db.pool().begin().await.map_err(map_error)?;
        let updated = sqlx::query(
            r#"UPDATE payment_attempts
                  SET status = $4,
                      provider_trade_no = $5,
                      paid_at = CASE WHEN $6::bigint IS NULL THEN paid_at
                                     ELSE to_timestamp($6) END,
                      updated_at = to_timestamp($7)
                WHERE tenant_id = $1 AND id = $2 AND status = $3"#,
        )
        .bind(tenant_id)
        .bind(transition.attempt_id.as_str())
        .bind(transition.expected.as_str())
        .bind(transition.next.as_str())
        .bind(provider_trade_no)
        .bind(transition.paid_at_unix.map(|value| value as i64))
        .bind(transition.updated_at_unix as i64)
        .execute(&mut *tx)
        .await
        .map_err(map_error)?;
        if updated.rows_affected() == 0 {
            tx.rollback().await.map_err(map_error)?;
            return Err("PAYMENT_STATE_CONFLICT: reconcile expected state mismatch".into());
        }
        insert_outbox_event(&mut *tx, &settlement_event).await?;
        insert_outbox_event(&mut *tx, &enqueue_event).await?;
        tx.commit().await.map_err(map_error)?;
        self.get_attempt(tenant_id, &transition.attempt_id)
            .await?
            .ok_or_else(|| "PAYMENT_NOT_FOUND: reconciled attempt vanished".into())
    }

    async fn finish_attempt_submission(
        &self,
        tenant_id: &str,
        attempt_id: &PaymentAttemptId,
        next: PaymentAttemptStatus,
        provider_trade_no: Option<&str>,
        action: Option<&PaymentAction>,
        failure_code: Option<&str>,
        failure_message: Option<&str>,
        updated_at_unix: u64,
        enqueue_event: Option<EventEnvelope>,
    ) -> Result<PaymentAttemptRecord, String> {
        let action = action
            .map(serde_json::to_value)
            .transpose()
            .map_err(|error| error.to_string())?;
        let mut tx = self.db.pool().begin().await.map_err(map_error)?;
        let result = sqlx::query(
            r#"UPDATE payment_attempts
                  SET status = $3, provider_trade_no = $4, client_action_json = $5,
                      failure_code = $6, failure_message = $7,
                      updated_at = to_timestamp($8)
                WHERE tenant_id = $1 AND id = $2 AND status = 'submitting'"#,
        )
        .bind(tenant_id)
        .bind(attempt_id.as_str())
        .bind(next.as_str())
        .bind(provider_trade_no)
        .bind(action)
        .bind(failure_code)
        .bind(failure_message)
        .bind(updated_at_unix as i64)
        .execute(&mut *tx)
        .await
        .map_err(map_error)?;
        if result.rows_affected() == 0 {
            tx.rollback().await.map_err(map_error)?;
            return Err("PAYMENT_STATE_CONFLICT: expected submitting".into());
        }
        if let Some(event) = enqueue_event {
            insert_outbox_event(&mut *tx, &event).await?;
        }
        tx.commit().await.map_err(map_error)?;
        self.get_attempt(tenant_id, attempt_id)
            .await?
            .ok_or_else(|| "PAYMENT_NOT_FOUND: updated attempt vanished".into())
    }

    async fn create_notification(
        &self,
        notification: PaymentNotificationRecord,
    ) -> Result<CreateNotificationResult, String> {
        let inserted = sqlx::query(
            r#"INSERT INTO payment_notifications
                 (id, tenant_id, binding_id, attempt_id, provider_event_id,
                  event_type, payload_sha256, sanitized_payload_json, status,
                  error_code, error_message, verified_at, processed_at, created_at)
               VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,
                       CASE WHEN $12::bigint IS NULL THEN NULL ELSE to_timestamp($12) END,
                       CASE WHEN $13::bigint IS NULL THEN NULL ELSE to_timestamp($13) END,
                       to_timestamp($14))
               ON CONFLICT (binding_id, provider_event_id) DO NOTHING"#,
        )
        .bind(notification.id.as_str())
        .bind(&notification.tenant_id)
        .bind(notification.binding_id.as_str())
        .bind(
            notification
                .attempt_id
                .as_ref()
                .map(PaymentAttemptId::as_str),
        )
        .bind(&notification.provider_event_id)
        .bind(&notification.event_type)
        .bind(&notification.payload_sha256)
        .bind(&notification.sanitized_payload_json)
        .bind(notification.status.as_str())
        .bind(&notification.error_code)
        .bind(&notification.error_message)
        .bind(notification.verified_at_unix.map(|value| value as i64))
        .bind(notification.processed_at_unix.map(|value| value as i64))
        .bind(notification.created_at_unix as i64)
        .execute(self.db.pool())
        .await
        .map_err(map_error)?
        .rows_affected()
            > 0;
        if inserted {
            return Ok(CreateNotificationResult::Created(notification));
        }
        let query =
            format!("{NOTIFICATION_SELECT} WHERE binding_id = $1 AND provider_event_id = $2");
        let row = sqlx::query(&query)
            .bind(notification.binding_id.as_str())
            .bind(&notification.provider_event_id)
            .fetch_one(self.db.pool())
            .await
            .map_err(map_error)?;
        Ok(CreateNotificationResult::Duplicate(notification_from_row(
            row,
        )?))
    }

    async fn get_notification(
        &self,
        binding_id: &PaymentBindingId,
        provider_event_id: &str,
    ) -> Result<Option<PaymentNotificationRecord>, String> {
        let query =
            format!("{NOTIFICATION_SELECT} WHERE binding_id = $1 AND provider_event_id = $2");
        let row = sqlx::query(&query)
            .bind(binding_id.as_str())
            .bind(provider_event_id)
            .fetch_optional(self.db.pool())
            .await
            .map_err(map_error)?;
        row.map(notification_from_row).transpose()
    }

    async fn get_notification_by_id(
        &self,
        tenant_id: &str,
        notification_id: &PaymentNotificationId,
    ) -> Result<Option<PaymentNotificationRecord>, String> {
        let query = format!("{NOTIFICATION_SELECT} WHERE tenant_id = $1 AND id = $2");
        let row = sqlx::query(&query)
            .bind(tenant_id)
            .bind(notification_id.as_str())
            .fetch_optional(self.db.pool())
            .await
            .map_err(map_error)?;
        row.map(notification_from_row).transpose()
    }

    async fn list_notifications(
        &self,
        tenant_id: &str,
        offset: u64,
        limit: u64,
    ) -> Result<(Vec<PaymentNotificationRecord>, u64), String> {
        let (total,): (i64,) =
            sqlx::query_as("SELECT COUNT(*) FROM payment_notifications WHERE tenant_id = $1")
                .bind(tenant_id)
                .fetch_one(self.db.pool())
                .await
                .map_err(map_error)?;
        let query = format!(
            "{NOTIFICATION_SELECT} WHERE tenant_id = $1 ORDER BY created_at DESC LIMIT $2 OFFSET $3"
        );
        let rows = sqlx::query(&query)
            .bind(tenant_id)
            .bind(limit as i64)
            .bind(offset as i64)
            .fetch_all(self.db.pool())
            .await
            .map_err(map_error)?;
        Ok((
            rows.into_iter()
                .map(notification_from_row)
                .collect::<Result<Vec<_>, _>>()?,
            total.max(0) as u64,
        ))
    }

    async fn apply_notification(
        &self,
        notification: PaymentNotificationRecord,
        transition: Option<AttemptTransition>,
        settlement_event: Option<EventEnvelope>,
        enqueue_event: Option<EventEnvelope>,
    ) -> Result<CreateNotificationResult, String> {
        let mut tx = self.db.pool().begin().await.map_err(map_error)?;
        let inserted = sqlx::query(
            r#"INSERT INTO payment_notifications
                 (id, tenant_id, binding_id, attempt_id, provider_event_id,
                  event_type, payload_sha256, sanitized_payload_json, status,
                  error_code, error_message, verified_at, processed_at, created_at)
               VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,
                       CASE WHEN $12::bigint IS NULL THEN NULL ELSE to_timestamp($12) END,
                       CASE WHEN $13::bigint IS NULL THEN NULL ELSE to_timestamp($13) END,
                       to_timestamp($14))
               ON CONFLICT (binding_id, provider_event_id) DO NOTHING"#,
        )
        .bind(notification.id.as_str())
        .bind(&notification.tenant_id)
        .bind(notification.binding_id.as_str())
        .bind(
            notification
                .attempt_id
                .as_ref()
                .map(PaymentAttemptId::as_str),
        )
        .bind(&notification.provider_event_id)
        .bind(&notification.event_type)
        .bind(&notification.payload_sha256)
        .bind(&notification.sanitized_payload_json)
        .bind(notification.status.as_str())
        .bind(&notification.error_code)
        .bind(&notification.error_message)
        .bind(notification.verified_at_unix.map(|value| value as i64))
        .bind(notification.processed_at_unix.map(|value| value as i64))
        .bind(notification.created_at_unix as i64)
        .execute(&mut *tx)
        .await
        .map_err(map_error)?
        .rows_affected()
            > 0;
        if !inserted {
            tx.rollback().await.map_err(map_error)?;
            let query =
                format!("{NOTIFICATION_SELECT} WHERE binding_id = $1 AND provider_event_id = $2");
            let row = sqlx::query(&query)
                .bind(notification.binding_id.as_str())
                .bind(&notification.provider_event_id)
                .fetch_one(self.db.pool())
                .await
                .map_err(map_error)?;
            return Ok(CreateNotificationResult::Duplicate(notification_from_row(
                row,
            )?));
        }
        if let Some(transition) = transition {
            let updated = sqlx::query(
                r#"UPDATE payment_attempts
                      SET status = $4,
                          updated_at = to_timestamp($5),
                          paid_at = CASE WHEN $6::bigint IS NULL THEN paid_at
                                         ELSE to_timestamp($6) END
                    WHERE tenant_id = $1 AND id = $2 AND status = $3"#,
            )
            .bind(&notification.tenant_id)
            .bind(transition.attempt_id.as_str())
            .bind(transition.expected.as_str())
            .bind(transition.next.as_str())
            .bind(transition.updated_at_unix as i64)
            .bind(transition.paid_at_unix.map(|value| value as i64))
            .execute(&mut *tx)
            .await
            .map_err(map_error)?;
            if updated.rows_affected() == 0 {
                tx.rollback().await.map_err(map_error)?;
                return Err("PAYMENT_STATE_CONFLICT: callback expected state mismatch".into());
            }
        }
        if let Some(event) = settlement_event {
            insert_outbox_event(&mut *tx, &event).await?;
        }
        if let Some(event) = enqueue_event {
            insert_outbox_event(&mut *tx, &event).await?;
        }
        tx.commit().await.map_err(map_error)?;
        Ok(CreateNotificationResult::Created(notification))
    }

    async fn create_refund(
        &self,
        refund: PaymentRefundRecord,
    ) -> Result<PaymentRefundRecord, String> {
        let mut tx = self.db.pool().begin().await.map_err(map_error)?;
        let attempt = sqlx::query(
            "SELECT amount_minor, status FROM payment_attempts \
             WHERE tenant_id = $1 AND id = $2 FOR UPDATE",
        )
        .bind(&refund.tenant_id)
        .bind(refund.attempt_id.as_str())
        .fetch_optional(&mut *tx)
        .await
        .map_err(map_error)?
        .ok_or_else(|| "PAYMENT_NOT_FOUND".to_string())?;
        let attempt_amount: i64 = attempt.try_get("amount_minor").map_err(map_error)?;
        let attempt_status = PaymentAttemptStatus::parse(
            &attempt.try_get::<String, _>("status").map_err(map_error)?,
        )
        .map_err(|error| error.to_string())?;
        if !matches!(
            attempt_status,
            PaymentAttemptStatus::Paid
                | PaymentAttemptStatus::Refunding
                | PaymentAttemptStatus::PartiallyRefunded
        ) {
            tx.rollback().await.map_err(map_error)?;
            return Err("PAYMENT_STATE_CONFLICT: attempt is not refundable".into());
        }
        let existing = sqlx::query(&format!(
            "{REFUND_SELECT} WHERE tenant_id = $1 AND attempt_id = $2 \
             AND idempotency_key = $3 LIMIT 1"
        ))
        .bind(&refund.tenant_id)
        .bind(refund.attempt_id.as_str())
        .bind(&refund.idempotency_key)
        .fetch_optional(&mut *tx)
        .await
        .map_err(map_error)?;
        if let Some(row) = existing {
            let existing = refund_from_row(row)?;
            tx.rollback().await.map_err(map_error)?;
            if existing.request_sha256 != refund.request_sha256 {
                return Err("PAYMENT_IDEMPOTENCY_CONFLICT: refund request differs".into());
            }
            return Ok(existing);
        }
        let (reserved,): (i64,) = sqlx::query_as(
            "SELECT COALESCE(SUM(amount_minor), 0)::bigint FROM payment_refunds \
             WHERE tenant_id = $1 AND attempt_id = $2 \
             AND (status NOT IN ('failed', 'closed') \
                  OR (status = 'failed' AND failure_code = $3))",
        )
        .bind(&refund.tenant_id)
        .bind(refund.attempt_id.as_str())
        .bind(crate::REFUND_ABNORMAL_FAILURE_CODE)
        .fetch_one(&mut *tx)
        .await
        .map_err(map_error)?;
        if refund.amount_minor > attempt_amount.saturating_sub(reserved) {
            tx.rollback().await.map_err(map_error)?;
            return Err("PAYMENT_AMOUNT_MISMATCH: refund exceeds remaining amount".into());
        }
        sqlx::query(
            r#"INSERT INTO payment_refunds
                 (id, tenant_id, attempt_id, out_refund_no, amount_minor, currency,
                  status, provider_refund_id, idempotency_key, request_sha256,
                  failure_code, failure_message, created_at, updated_at)
               VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,to_timestamp($13),
                       to_timestamp($13))
               ON CONFLICT DO NOTHING"#,
        )
        .bind(refund.id.as_str())
        .bind(&refund.tenant_id)
        .bind(refund.attempt_id.as_str())
        .bind(&refund.out_refund_no)
        .bind(refund.amount_minor)
        .bind(&refund.currency)
        .bind(refund.status.as_str())
        .bind(&refund.provider_refund_id)
        .bind(&refund.idempotency_key)
        .bind(&refund.request_sha256)
        .bind(&refund.failure_code)
        .bind(&refund.failure_message)
        .bind(refund.created_at_unix as i64)
        .execute(&mut *tx)
        .await
        .map_err(map_error)?;
        sqlx::query(
            "UPDATE payment_attempts SET status = 'refunding', updated_at = to_timestamp($3) \
             WHERE tenant_id = $1 AND id = $2 \
             AND status IN ('paid', 'partially_refunded', 'refunding')",
        )
        .bind(&refund.tenant_id)
        .bind(refund.attempt_id.as_str())
        .bind(refund.updated_at_unix as i64)
        .execute(&mut *tx)
        .await
        .map_err(map_error)?;
        tx.commit().await.map_err(map_error)?;
        Ok(refund)
    }

    async fn get_refund(
        &self,
        tenant_id: &str,
        refund_id: &PaymentRefundId,
    ) -> Result<Option<PaymentRefundRecord>, String> {
        let query = format!("{REFUND_SELECT} WHERE tenant_id = $1 AND id = $2");
        let row = sqlx::query(&query)
            .bind(tenant_id)
            .bind(refund_id.as_str())
            .fetch_optional(self.db.pool())
            .await
            .map_err(map_error)?;
        row.map(refund_from_row).transpose()
    }

    async fn get_refund_by_out_refund_no(
        &self,
        tenant_id: &str,
        out_refund_no: &str,
    ) -> Result<Option<PaymentRefundRecord>, String> {
        let query = format!("{REFUND_SELECT} WHERE tenant_id = $1 AND out_refund_no = $2");
        let row = sqlx::query(&query)
            .bind(tenant_id)
            .bind(out_refund_no)
            .fetch_optional(self.db.pool())
            .await
            .map_err(map_error)?;
        row.map(refund_from_row).transpose()
    }

    async fn list_refunds_for_attempt(
        &self,
        tenant_id: &str,
        attempt_id: &PaymentAttemptId,
    ) -> Result<Vec<PaymentRefundRecord>, String> {
        let query =
            format!("{REFUND_SELECT} WHERE tenant_id = $1 AND attempt_id = $2 ORDER BY created_at");
        let rows = sqlx::query(&query)
            .bind(tenant_id)
            .bind(attempt_id.as_str())
            .fetch_all(self.db.pool())
            .await
            .map_err(map_error)?;
        rows.into_iter().map(refund_from_row).collect()
    }

    async fn list_refunds(
        &self,
        tenant_id: &str,
        offset: u64,
        limit: u64,
    ) -> Result<(Vec<PaymentRefundRecord>, u64), String> {
        let (total,): (i64,) =
            sqlx::query_as("SELECT COUNT(*) FROM payment_refunds WHERE tenant_id = $1")
                .bind(tenant_id)
                .fetch_one(self.db.pool())
                .await
                .map_err(map_error)?;
        let query = format!(
            "{REFUND_SELECT} WHERE tenant_id = $1 ORDER BY created_at DESC LIMIT $2 OFFSET $3"
        );
        let rows = sqlx::query(&query)
            .bind(tenant_id)
            .bind(limit as i64)
            .bind(offset as i64)
            .fetch_all(self.db.pool())
            .await
            .map_err(map_error)?;
        Ok((
            rows.into_iter()
                .map(refund_from_row)
                .collect::<Result<Vec<_>, _>>()?,
            total.max(0) as u64,
        ))
    }

    async fn list_stale_submitting_refunds(
        &self,
        cutoff_unix: u64,
        limit: u64,
    ) -> Result<Vec<PaymentRefundRecord>, String> {
        let query = format!(
            "{REFUND_SELECT} WHERE status IN ('submitting', 'pending', 'unknown') \
             AND updated_at <= to_timestamp($1) \
             ORDER BY updated_at, id LIMIT $2"
        );
        let rows = sqlx::query(&query)
            .bind(cutoff_unix as i64)
            .bind(limit as i64)
            .fetch_all(self.db.pool())
            .await
            .map_err(map_error)?;
        rows.into_iter().map(refund_from_row).collect()
    }

    async fn update_refund(
        &self,
        refund: PaymentRefundRecord,
        expected_status: PaymentRefundStatus,
    ) -> Result<PaymentRefundRecord, String> {
        let result = sqlx::query(
            r#"UPDATE payment_refunds
                  SET status = $3, provider_refund_id = $4, failure_code = $5,
                      failure_message = $6, updated_at = to_timestamp($7)
                WHERE tenant_id = $1 AND id = $2 AND status = $8"#,
        )
        .bind(&refund.tenant_id)
        .bind(refund.id.as_str())
        .bind(refund.status.as_str())
        .bind(&refund.provider_refund_id)
        .bind(&refund.failure_code)
        .bind(&refund.failure_message)
        .bind(refund.updated_at_unix as i64)
        .bind(expected_status.as_str())
        .execute(self.db.pool())
        .await
        .map_err(map_error)?;
        if result.rows_affected() == 0 {
            return Err("PAYMENT_STATE_CONFLICT: refund state mismatch".into());
        }
        self.get_refund(&refund.tenant_id, &refund.id)
            .await?
            .ok_or_else(|| "PAYMENT_NOT_FOUND: updated refund vanished".into())
    }

    async fn apply_refund_result(
        &self,
        refund: PaymentRefundRecord,
        expected_status: PaymentRefundStatus,
        enqueue_event: Option<EventEnvelope>,
    ) -> Result<PaymentRefundRecord, String> {
        let mut tx = self.db.pool().begin().await.map_err(map_error)?;
        let (attempt_amount,): (i64,) = sqlx::query_as(
            "SELECT amount_minor FROM payment_attempts \
             WHERE tenant_id = $1 AND id = $2 FOR UPDATE",
        )
        .bind(&refund.tenant_id)
        .bind(refund.attempt_id.as_str())
        .fetch_one(&mut *tx)
        .await
        .map_err(map_error)?;
        let updated = sqlx::query(
            r#"UPDATE payment_refunds
                  SET status = $3, provider_refund_id = $4, failure_code = $5,
                      failure_message = $6, updated_at = to_timestamp($7)
                WHERE tenant_id = $1 AND id = $2 AND status = $8"#,
        )
        .bind(&refund.tenant_id)
        .bind(refund.id.as_str())
        .bind(refund.status.as_str())
        .bind(&refund.provider_refund_id)
        .bind(&refund.failure_code)
        .bind(&refund.failure_message)
        .bind(refund.updated_at_unix as i64)
        .bind(expected_status.as_str())
        .execute(&mut *tx)
        .await
        .map_err(map_error)?;
        if updated.rows_affected() == 0 {
            tx.rollback().await.map_err(map_error)?;
            return Err("PAYMENT_STATE_CONFLICT: refund state mismatch".into());
        }
        let (succeeded,): (i64,) = sqlx::query_as(
            "SELECT COALESCE(SUM(amount_minor), 0)::bigint FROM payment_refunds \
             WHERE tenant_id = $1 AND attempt_id = $2 AND status = 'succeeded'",
        )
        .bind(&refund.tenant_id)
        .bind(refund.attempt_id.as_str())
        .fetch_one(&mut *tx)
        .await
        .map_err(map_error)?;
        if refund.status == PaymentRefundStatus::Succeeded && succeeded > attempt_amount {
            tx.rollback().await.map_err(map_error)?;
            return Err(format!(
                "PAYMENT_AMOUNT_MISMATCH: refund total {succeeded} exceeds paid amount {attempt_amount}"
            ));
        }
        let (active,): (i64,) = sqlx::query_as(
            "SELECT COUNT(*)::bigint FROM payment_refunds \
             WHERE tenant_id = $1 AND attempt_id = $2 \
             AND status IN ('submitting', 'pending', 'unknown')",
        )
        .bind(&refund.tenant_id)
        .bind(refund.attempt_id.as_str())
        .fetch_one(&mut *tx)
        .await
        .map_err(map_error)?;
        let next = if succeeded >= attempt_amount {
            PaymentAttemptStatus::Refunded
        } else if active > 0 {
            PaymentAttemptStatus::Refunding
        } else if succeeded > 0 {
            PaymentAttemptStatus::PartiallyRefunded
        } else {
            PaymentAttemptStatus::Paid
        };
        sqlx::query(
            "UPDATE payment_attempts SET status = $3, updated_at = to_timestamp($4) \
             WHERE tenant_id = $1 AND id = $2",
        )
        .bind(&refund.tenant_id)
        .bind(refund.attempt_id.as_str())
        .bind(next.as_str())
        .bind(refund.updated_at_unix as i64)
        .execute(&mut *tx)
        .await
        .map_err(map_error)?;
        if let Some(event) = enqueue_event {
            insert_outbox_event(&mut *tx, &event).await?;
        }
        tx.commit().await.map_err(map_error)?;
        self.get_refund(&refund.tenant_id, &refund.id)
            .await?
            .ok_or_else(|| "PAYMENT_NOT_FOUND: updated refund vanished".into())
    }

    async fn append_outbox(&self, event: EventEnvelope) -> Result<(), String> {
        let mut tx = self.db.pool().begin().await.map_err(map_error)?;
        insert_outbox_event(&mut *tx, &event).await?;
        tx.commit().await.map_err(map_error)?;
        Ok(())
    }

    async fn payment_health(
        &self,
        tenant_id: &str,
        now_unix: u64,
    ) -> Result<PaymentHealth, String> {
        let now = now_unix as i64;
        let row = sqlx::query(
            r#"
SELECT
  (SELECT count(*) FROM payment_attempts
    WHERE tenant_id = $1 AND status = 'pending'
      AND created_at <= to_timestamp($2 - 2100))::bigint AS pending_over_35m,
  (SELECT count(*) FROM payment_attempts
    WHERE tenant_id = $1 AND status = 'unknown'
      AND created_at <= to_timestamp($2 - 900))::bigint AS unknown_over_15m,
  (SELECT count(*) FROM payment_refunds
    WHERE tenant_id = $1 AND status IN ('submitting','pending','unknown')
      AND created_at <= to_timestamp($2 - 1800))::bigint AS refund_pending_over_30m,
  (SELECT count(*) FROM payment_notifications
    WHERE tenant_id = $1
      AND created_at >= to_timestamp($2 - 3600))::bigint AS notifications_last_hour
"#,
        )
        .bind(tenant_id)
        .bind(now)
        .fetch_one(self.db.pool())
        .await
        .map_err(map_error)?;
        Ok(PaymentHealth {
            pending_over_35m: row
                .try_get::<i64, _>("pending_over_35m")
                .map_err(map_error)? as u64,
            unknown_over_15m: row
                .try_get::<i64, _>("unknown_over_15m")
                .map_err(map_error)? as u64,
            refund_pending_over_30m: row
                .try_get::<i64, _>("refund_pending_over_30m")
                .map_err(map_error)? as u64,
            notifications_last_hour: row
                .try_get::<i64, _>("notifications_last_hour")
                .map_err(map_error)? as u64,
        })
    }

    async fn list_attempts_between(
        &self,
        tenant_id: &str,
        from_unix: u64,
        to_unix: u64,
        limit: u64,
    ) -> Result<Vec<PaymentAttemptRecord>, String> {
        let query = format!(
            "{ATTEMPT_SELECT} WHERE tenant_id = $1 \
             AND created_at >= to_timestamp($2) AND created_at < to_timestamp($3) \
             ORDER BY created_at, id LIMIT $4"
        );
        let rows = sqlx::query(&query)
            .bind(tenant_id)
            .bind(from_unix as i64)
            .bind(to_unix as i64)
            .bind(limit as i64)
            .fetch_all(self.db.pool())
            .await
            .map_err(map_error)?;
        rows.into_iter().map(attempt_from_row).collect()
    }

    async fn list_refunds_between(
        &self,
        tenant_id: &str,
        from_unix: u64,
        to_unix: u64,
        limit: u64,
    ) -> Result<Vec<PaymentRefundRecord>, String> {
        let query = format!(
            "{REFUND_SELECT} WHERE tenant_id = $1 \
             AND created_at >= to_timestamp($2) AND created_at < to_timestamp($3) \
             ORDER BY created_at, id LIMIT $4"
        );
        let rows = sqlx::query(&query)
            .bind(tenant_id)
            .bind(from_unix as i64)
            .bind(to_unix as i64)
            .bind(limit as i64)
            .fetch_all(self.db.pool())
            .await
            .map_err(map_error)?;
        rows.into_iter().map(refund_from_row).collect()
    }
}
