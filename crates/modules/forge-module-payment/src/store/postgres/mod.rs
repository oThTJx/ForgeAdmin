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

use super::{PaymentAttempts, PaymentBindings, PaymentNotifications, PaymentRefunds, PaymentReporting};

mod bindings;
mod attempts;
mod notifications;
mod refunds;
mod reporting;

impl PaymentStore for PgPaymentStore {}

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
