//! W8-2b: the delivery worker sends due webhooks and defers/dead-letters failures.

use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use forge_events::webhook::{
    DeliveryState, WebhookDelivery, WebhookQueue, WebhookStore, WebhookTransport, WebhookWorker,
};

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

struct Fails(Arc<AtomicUsize>);

impl WebhookTransport for Fails {
    fn deliver<'a>(
        &'a self,
        _delivery: &'a WebhookDelivery,
        _signature: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<(), String>> + Send + 'a>> {
        let hits = Arc::clone(&self.0);
        Box::pin(async move {
            hits.fetch_add(1, Ordering::SeqCst);
            Err("transport down".into())
        })
    }
}

fn delivery(id: &str) -> WebhookDelivery {
    WebhookDelivery {
        id: id.into(),
        endpoint: "https://hook.acme.test/x".into(),
        payload: r#"{"ok":true}"#.into(),
        attempts: 0,
        next_attempt_unix: 0,
        state: DeliveryState::Pending,
    }
}

#[tokio::test]
async fn delivers_due_rows_and_clears_them() {
    let mut queue = WebhookStore::default();
    queue.enqueue(delivery("evt-1"));
    queue.enqueue(delivery("evt-2"));
    let worker = WebhookWorker::new(b"secret".to_vec(), 3, 10);

    let report = worker.run_once(&mut queue, &AlwaysOk, 1_000).await.unwrap();
    assert_eq!(report.delivered, 2);
    assert_eq!(report.retried, 0);
    assert_eq!(report.dead, 0);
    assert!(queue.due(1_000, 10).await.unwrap().is_empty());
}

#[tokio::test]
async fn failures_back_off_then_dead_letter() {
    let hits = Arc::new(AtomicUsize::new(0));
    let mut queue = WebhookStore::default();
    queue.enqueue(delivery("evt-1"));
    let worker = WebhookWorker::new(b"secret".to_vec(), 2, 10);

    let first = worker
        .run_once(&mut queue, &Fails(Arc::clone(&hits)), 1_000)
        .await
        .unwrap();
    assert_eq!(first.retried, 1);
    assert_eq!(first.dead, 0);
    // Backoff means it is not due in the same second.
    assert!(queue.due(1_000, 10).await.unwrap().is_empty());

    let second = worker
        .run_once(&mut queue, &Fails(Arc::clone(&hits)), 2_000)
        .await
        .unwrap();
    assert_eq!(second.dead, 1);
    assert_eq!(hits.load(Ordering::SeqCst), 2);
}

#[test]
fn signature_is_bound_to_the_payload() {
    let worker = WebhookWorker::new(b"secret".to_vec(), 3, 10);
    let signature = worker.signature(r#"{"ok":true}"#);
    assert!(forge_events::webhook::verify(
        br#"{"ok":true}"#,
        b"secret",
        &signature
    ));
    assert!(!forge_events::webhook::verify(
        br#"{"ok":false}"#,
        b"secret",
        &signature
    ));
}
