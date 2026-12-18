#![cfg(feature = "postgres")]

use forge_contracts::capability::TenantScope;
use forge_data_postgres::PgDatabase;
use forge_events::EventEnvelope;
use forge_module_integrations_api::ProviderKey;
use forge_module_payment::{
    payment_migration_fragments, AttemptTransition, CreateAttemptResult, CreateNotificationResult,
    MemoryPaymentRateLimiter, PaymentAttemptRecord, PaymentBindingRecord, PaymentClock,
    PaymentConfigScope, PaymentMethodRecord, PaymentNotificationRecord, PaymentRateLimiter,
    PaymentRateLimits, PaymentRefundRecord, PgPaymentRateLimiter, PgPaymentStore,
    SystemPaymentClock,
};
use forge_module_payment_api::{
    PaymentAttemptId, PaymentAttemptStatus, PaymentBindingId, PaymentMethodId,
    PaymentNotificationId, PaymentNotificationStatus, PaymentRefundId, PaymentRefundStatus,
    PaymentScene,
};
use serde_json::json;
use std::sync::Arc;

fn require_pg_url() -> Option<String> {
    match std::env::var("FORGE_TEST_DATABASE_URL") {
        Ok(url) => Some(url),
        Err(_) => {
            assert!(
                std::env::var("FORGE_REQUIRE_PG_TESTS").is_err(),
                "FORGE_REQUIRE_PG_TESTS=1 but FORGE_TEST_DATABASE_URL is unset"
            );
            None
        }
    }
}

async fn connect_and_migrate(url: &str) -> PgDatabase {
    let db = PgDatabase::connect(url).await.expect("connect");
    sqlx::raw_sql(
        r#"
CREATE TABLE IF NOT EXISTS integration_applications (id TEXT PRIMARY KEY);
CREATE TABLE IF NOT EXISTS integration_merchant_credentials (id TEXT PRIMARY KEY);
INSERT INTO integration_applications (id) VALUES ('app-1') ON CONFLICT DO NOTHING;
INSERT INTO integration_merchant_credentials (id) VALUES ('merchant-1') ON CONFLICT DO NOTHING;
"#,
    )
    .execute(db.pool())
    .await
    .expect("bootstrap parents");
    sqlx::raw_sql(sqlx::AssertSqlSafe(
        forge_data_postgres::PG_OUTBOX_SCHEMA_SQL,
    ))
    .execute(db.pool())
    .await
    .expect("bootstrap outbox");
    for fragment in payment_migration_fragments() {
        sqlx::raw_sql(sqlx::AssertSqlSafe(fragment.up_sql))
            .execute(db.pool())
            .await
            .unwrap_or_else(|error| panic!("migrate {}: {error}", fragment.name));
    }
    sqlx::raw_sql(
        "TRUNCATE payment_rate_limits, payment_refunds, payment_notifications, payment_attempts, payment_methods, payment_bindings CASCADE",
    )
    .execute(db.pool())
    .await
    .expect("truncate");
    db
}

async fn seed_binding_method(store: &PgPaymentStore) {
    let scope = PaymentConfigScope::tenant("acme").unwrap();
    store
        .upsert_binding(
            &scope,
            PaymentBindingRecord {
                id: PaymentBindingId::new("binding-1"),
                public_id: "bind-public-1".into(),
                tenant_id: "acme".into(),
                application_id: "app-1".into(),
                merchant_credential_id: "merchant-1".into(),
                enabled: true,
            },
        )
        .await
        .unwrap();
    store
        .upsert_method(
            &scope,
            PaymentMethodRecord {
                id: PaymentMethodId::new("pm-1"),
                tenant_id: "acme".into(),
                binding_id: PaymentBindingId::new("binding-1"),
                provider: ProviderKey::wechat(),
                scene: PaymentScene::WechatNative,
                display_name: "Native".into(),
                allowed_return_urls: Vec::new(),
                enabled: true,
                config_version: 1,
            },
        )
        .await
        .unwrap();
}

fn attempt(id: &str, out_trade_no: &str, idem: &str, payable: &str) -> PaymentAttemptRecord {
    PaymentAttemptRecord {
        id: PaymentAttemptId::new(id),
        tenant_id: "acme".into(),
        method_id: PaymentMethodId::new("pm-1"),
        provider: ProviderKey::wechat(),
        scene: PaymentScene::WechatNative,
        binding_id: PaymentBindingId::new("binding-1"),
        application_id: "app-1".into(),
        merchant_credential_id: "merchant-1".into(),
        merchant_key_version_id: "merchant-1:1".into(),
        config_version: 1,
        source: "orders".into(),
        payable_id: payable.into(),
        out_trade_no: out_trade_no.into(),
        amount_minor: 100,
        currency: "CNY".into(),
        status: PaymentAttemptStatus::Pending,
        idempotency_key: idem.into(),
        request_sha256: "hash-1".into(),
        provider_trade_no: None,
        client_action_json: None,
        failure_code: None,
        failure_message: None,
        expires_at_unix: Some(1_900),
        paid_at_unix: None,
        created_at_unix: 100,
        updated_at_unix: 100,
    }
}

#[tokio::test]
async fn concurrent_idempotent_create_keeps_one_attempt() {
    let Some(url) = require_pg_url() else {
        return;
    };
    let db = connect_and_migrate(&url).await;
    let store = Arc::new(PgPaymentStore::new(db));
    seed_binding_method(&store).await;
    let left = attempt("a-left", "trade-1", "idem-1", "order-1");
    let right = attempt("a-right", "trade-1", "idem-1", "order-1");
    let (a, b) = tokio::join!(store.create_attempt(left), store.create_attempt(right));
    let a = a.unwrap();
    let b = b.unwrap();
    assert!(matches!(
        (&a, &b),
        (
            CreateAttemptResult::Created(_),
            CreateAttemptResult::Existing(_)
        ) | (
            CreateAttemptResult::Existing(_),
            CreateAttemptResult::Created(_)
        ) | (
            CreateAttemptResult::Existing(_),
            CreateAttemptResult::Existing(_)
        )
    ));
    let (rows, total) = store.list_attempts("acme", 0, 10).await.unwrap();
    assert_eq!(total, 1);
    assert_eq!(rows.len(), 1);
}

#[tokio::test]
async fn concurrent_distinct_keys_keep_one_active_attempt() {
    let Some(url) = require_pg_url() else {
        return;
    };
    let db = connect_and_migrate(&url).await;
    let store = Arc::new(PgPaymentStore::new(db));
    seed_binding_method(&store).await;
    let left = attempt("a-left", "trade-a", "idem-a", "order-shared");
    let right = attempt("a-right", "trade-b", "idem-b", "order-shared");
    let (a, b) = tokio::join!(store.create_attempt(left), store.create_attempt(right));
    let ok = [a.is_ok(), b.is_ok()].into_iter().filter(|v| *v).count();
    assert_eq!(ok, 1, "partial unique index must keep one active attempt");
    let (rows, total) = store.list_attempts("acme", 0, 10).await.unwrap();
    assert_eq!(total, 1);
    assert_eq!(rows.len(), 1);
}

#[tokio::test]
async fn duplicate_callback_inserts_one_notification_and_event() {
    let Some(url) = require_pg_url() else {
        return;
    };
    let db = connect_and_migrate(&url).await;
    let store = Arc::new(PgPaymentStore::new(db));
    seed_binding_method(&store).await;
    store
        .create_attempt(attempt("attempt-1", "trade-1", "idem-1", "order-1"))
        .await
        .unwrap();
    let notification = PaymentNotificationRecord {
        id: PaymentNotificationId::new("n1"),
        tenant_id: "acme".into(),
        binding_id: PaymentBindingId::new("binding-1"),
        attempt_id: Some(PaymentAttemptId::new("attempt-1")),
        provider_event_id: "evt-1".into(),
        event_type: "paid".into(),
        payload_sha256: "phash".into(),
        sanitized_payload_json: json!({"merchant_id":"mch-1","app_id":"wx"}),
        status: PaymentNotificationStatus::Applied,
        error_code: None,
        error_message: None,
        verified_at_unix: Some(100),
        processed_at_unix: Some(100),
        created_at_unix: 100,
    };
    let transition = AttemptTransition {
        attempt_id: PaymentAttemptId::new("attempt-1"),
        expected: PaymentAttemptStatus::Pending,
        next: PaymentAttemptStatus::Paid,
        updated_at_unix: 101,
        paid_at_unix: Some(101),
    };
    let settlement = EventEnvelope::new(
        TenantScope::Global,
        "payment.settled",
        json!({"attempt_id":"attempt-1"}),
    );
    let first = store
        .apply_notification(
            notification.clone(),
            Some(transition.clone()),
            Some(settlement.clone()),
            None,
        )
        .await
        .unwrap();
    let second = store
        .apply_notification(notification, Some(transition), Some(settlement), None)
        .await
        .unwrap();
    assert!(matches!(first, CreateNotificationResult::Created(_)));
    assert!(matches!(second, CreateNotificationResult::Duplicate(_)));
    let (rows, total) = store.list_notifications("acme", 0, 10).await.unwrap();
    assert_eq!(total, 1);
    assert_eq!(rows.len(), 1);
}

#[tokio::test]
async fn expiry_health_and_shared_rate_limit_queries() {
    let Some(url) = require_pg_url() else {
        return;
    };
    let db = connect_and_migrate(&url).await;
    let store = Arc::new(PgPaymentStore::new(db.clone()));
    seed_binding_method(&store).await;
    let mut pending = attempt("pending-1", "trade-p", "idem-p", "order-p");
    pending.created_at_unix = 100;
    store.create_attempt(pending).await.unwrap();
    let mut unknown = attempt("unknown-1", "trade-u", "idem-u", "order-u");
    unknown.status = PaymentAttemptStatus::Unknown;
    unknown.created_at_unix = 2_000;
    store.create_attempt(unknown).await.unwrap();
    let mut paid = attempt("paid-1", "trade-paid", "idem-paid", "order-paid");
    paid.status = PaymentAttemptStatus::Paid;
    store.create_attempt(paid).await.unwrap();
    store
        .create_refund(PaymentRefundRecord {
            id: PaymentRefundId::new("refund-1"),
            tenant_id: "acme".into(),
            attempt_id: PaymentAttemptId::new("paid-1"),
            out_refund_no: "refund-trade-1".into(),
            amount_minor: 10,
            currency: "CNY".into(),
            status: PaymentRefundStatus::Pending,
            provider_refund_id: None,
            idempotency_key: "ridem".into(),
            request_sha256: "rhash".into(),
            failure_code: None,
            failure_message: None,
            created_at_unix: 100,
            updated_at_unix: 100,
        })
        .await
        .unwrap();
    store
        .create_notification(PaymentNotificationRecord {
            id: PaymentNotificationId::new("n-health"),
            tenant_id: "acme".into(),
            binding_id: PaymentBindingId::new("binding-1"),
            attempt_id: None,
            provider_event_id: "evt-health".into(),
            event_type: "paid".into(),
            payload_sha256: "ph".into(),
            sanitized_payload_json: json!({}),
            status: PaymentNotificationStatus::Verified,
            error_code: None,
            error_message: None,
            verified_at_unix: Some(2_950),
            processed_at_unix: None,
            created_at_unix: 2_950,
        })
        .await
        .unwrap();
    let health = store.payment_health("acme", 3_000).await.unwrap();
    assert_eq!(health.pending_over_35m, 1);
    assert_eq!(health.unknown_over_15m, 1);
    assert_eq!(health.refund_pending_over_30m, 1);
    assert_eq!(health.notifications_last_hour, 1);

    let limiter = PgPaymentRateLimiter::new(db, Arc::new(SystemPaymentClock));
    assert!(limiter.hit("payment:create:pg", 2, 60).await.unwrap());
    assert!(limiter.hit("payment:create:pg", 2, 60).await.unwrap());
    assert!(!limiter.hit("payment:create:pg", 2, 60).await.unwrap());
    let _ = PaymentRateLimits::default();
    let _ = MemoryPaymentRateLimiter::new(Arc::new(FixedClock) as Arc<dyn PaymentClock>);
}

#[tokio::test]
async fn expires_at_round_trips_through_postgres() {
    let Some(url) = require_pg_url() else {
        return;
    };
    let db = connect_and_migrate(&url).await;
    let store = PgPaymentStore::new(db);
    seed_binding_method(&store).await;
    store
        .create_attempt(attempt("exp-1", "trade-exp", "idem-exp", "order-exp"))
        .await
        .unwrap();
    let loaded = store
        .get_attempt("acme", &PaymentAttemptId::new("exp-1"))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(loaded.expires_at_unix, Some(1_900));
}

struct FixedClock;
impl PaymentClock for FixedClock {
    fn now_unix(&self) -> u64 {
        1_000
    }
}

use forge_module_payment::*;
