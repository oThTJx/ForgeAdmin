//! W8-2b: webhook deliveries persist, retry on schedule, and dead-letter.

#![cfg(feature = "postgres")]

use forge_events::webhook::{DeliveryState, WebhookDelivery};
use forge_events::webhook_pg::PgWebhookStore;
use forge_events::webhook::{WebhookTransport, WebhookWorker};
use std::future::Future;
use std::pin::Pin;

/// Both tests mutate the same table; serialize them in-process.
static TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

struct AlwaysOk;

impl WebhookTransport for AlwaysOk {
    fn deliver<'a>(
        &'a self,
        _delivery: &'a WebhookDelivery,
        _signature: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<(), String>> + Send + 'a>> {
        Box::pin(async { Ok(()) })
    }
}

struct AlwaysFails;

impl WebhookTransport for AlwaysFails {
    fn deliver<'a>(
        &'a self,
        _delivery: &'a WebhookDelivery,
        _signature: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<(), String>> + Send + 'a>> {
        Box::pin(async { Err("down".into()) })
    }
}

fn test_pg_url() -> Option<String> {
    match std::env::var("FORGE_TEST_DATABASE_URL") {
        Ok(url) if !url.trim().is_empty() => Some(url),
        _ => None,
    }
}

fn delivery(id: &str) -> WebhookDelivery {
    WebhookDelivery {
        id: id.into(),
        endpoint: "https://hook.acme.test/x".into(),
        payload: r#"{"hello":"world"}"#.into(),
        attempts: 0,
        next_attempt_unix: 0,
        state: DeliveryState::Pending,
    }
}

#[tokio::test]
async fn deliveries_are_idempotent_and_dead_letter_after_max_attempts() {
    let Some(url) = test_pg_url() else {
        return;
    };
    let _guard = TEST_LOCK.lock().expect("test lock");
    let db = forge_data_postgres::PgDatabase::connect(&url)
        .await
        .expect("connect FORGE_TEST_DATABASE_URL");
    let store = PgWebhookStore::new(db.clone());
    store.ensure_schema().await.expect("schema");
    sqlx::raw_sql("DELETE FROM forge_webhook_deliveries;")
        .execute(db.pool())
        .await
        .expect("reset deliveries");

    assert!(store.enqueue(&delivery("pg-hook-1")).await.unwrap());
    // Replaying the same event id must not queue a second delivery.
    assert!(!store.enqueue(&delivery("pg-hook-1")).await.unwrap());

    let due = store.due(0, 10).await.unwrap();
    assert_eq!(due.len(), 1);
    assert_eq!(due[0].id, "pg-hook-1");

    let after_first = store.fail("pg-hook-1", 1_000, 2).await.unwrap();
    assert_eq!(after_first.state, DeliveryState::Pending);
    assert_eq!(after_first.attempts, 1);
    // Not due before its backoff timestamp.
    assert!(store.due(1_000, 10).await.unwrap().is_empty());

    let after_second = store.fail("pg-hook-1", 1_000, 2).await.unwrap();
    assert_eq!(after_second.state, DeliveryState::Dead);
    let dead = store.dead_letters().await.unwrap();
    assert!(dead.iter().any(|row| row.id == "pg-hook-1"));
}

#[tokio::test]
async fn worker_drives_the_postgres_queue() {
    let Some(url) = test_pg_url() else {
        return;
    };
    let _guard = TEST_LOCK.lock().expect("test lock");
    let db = forge_data_postgres::PgDatabase::connect(&url)
        .await
        .expect("connect FORGE_TEST_DATABASE_URL");
    let mut store = PgWebhookStore::new(db.clone());
    store.ensure_schema().await.expect("schema");
    sqlx::raw_sql("DELETE FROM forge_webhook_deliveries;")
        .execute(db.pool())
        .await
        .expect("reset deliveries");
    store.enqueue(&delivery("pg-worker-ok")).await.unwrap();
    store.enqueue(&delivery("pg-worker-bad")).await.unwrap();

    let worker = WebhookWorker::new(b"secret".to_vec(), 1, 10);
    let report = worker.run_once(&mut store, &AlwaysOk, 0).await.unwrap();
    assert_eq!(report.delivered, 2);
    assert!(store.due(0, 10).await.unwrap().is_empty());

    // Max attempts = 1: a transport error dead-letters immediately.
    store.enqueue(&delivery("pg-worker-fail")).await.unwrap();
    let report = worker
        .run_once(&mut store, &AlwaysFails, 0)
        .await
        .unwrap();
    assert_eq!(report.dead, 1);
    let dead = store.dead_letters().await.unwrap();
    assert!(dead.iter().any(|row| row.id == "pg-worker-fail"));
}
