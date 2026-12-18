use forge_contracts::capability::TenantScope;
use forge_contracts::events::EventEnvelope;
use forge_data::{MemoryDatabase, Transaction};
use forge_events::{
    EventDispatcher, EventError, EventHandler, EventPublisher, MemoryOutboxStore, OutboxRelay,
    OutboxStore,
};
use forge_kernel::core::Cancellation;
use serde_json::json;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

struct CountingHandler {
    hits: Arc<AtomicUsize>,
    fail: bool,
}

impl EventHandler for CountingHandler {
    fn handle<'a>(&'a self, _event: &'a EventEnvelope) -> forge_events::EventFuture<'a, ()> {
        Box::pin(async move {
            self.hits.fetch_add(1, Ordering::SeqCst);
            if self.fail {
                Err(EventError::Publish("handler boom".into()))
            } else {
                Ok(())
            }
        })
    }
}

#[tokio::test]
async fn exact_topic_fanout_and_no_listener_ok() {
    let hits = Arc::new(AtomicUsize::new(0));
    let mut dispatcher = EventDispatcher::default();
    dispatcher.subscribe(
        "orders.created",
        Arc::new(CountingHandler {
            hits: hits.clone(),
            fail: false,
        }),
    );

    dispatcher
        .publish(&EventEnvelope::new(
            TenantScope::Global,
            "orders.created",
            json!({}),
        ))
        .await
        .unwrap();
    assert_eq!(hits.load(Ordering::SeqCst), 1);

    // Wrong topic / no listeners is success (at-least-once relay can mark published).
    dispatcher
        .publish(&EventEnvelope::new(
            TenantScope::Global,
            "orders.updated",
            json!({}),
        ))
        .await
        .unwrap();
    assert_eq!(hits.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn duplicate_subscription_receives_twice() {
    let hits = Arc::new(AtomicUsize::new(0));
    let mut dispatcher = EventDispatcher::default();
    let handler: Arc<dyn EventHandler> = Arc::new(CountingHandler {
        hits: hits.clone(),
        fail: false,
    });
    dispatcher.subscribe("demo.x", handler.clone());
    dispatcher.subscribe("demo.x", handler);
    dispatcher
        .publish(&EventEnvelope::new(
            TenantScope::Global,
            "demo.x",
            json!({}),
        ))
        .await
        .unwrap();
    assert_eq!(hits.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn handler_failure_propagates_after_all_attempted() {
    let ok_hits = Arc::new(AtomicUsize::new(0));
    let fail_hits = Arc::new(AtomicUsize::new(0));
    let mut dispatcher = EventDispatcher::default();
    dispatcher.subscribe(
        "demo.fail",
        Arc::new(CountingHandler {
            hits: fail_hits.clone(),
            fail: true,
        }),
    );
    dispatcher.subscribe(
        "demo.fail",
        Arc::new(CountingHandler {
            hits: ok_hits.clone(),
            fail: false,
        }),
    );

    let err = dispatcher
        .publish(&EventEnvelope::new(
            TenantScope::Global,
            "demo.fail",
            json!({}),
        ))
        .await
        .expect_err("must fail");
    assert!(err.to_string().contains("handler boom"), "{err}");
    assert_eq!(fail_hits.load(Ordering::SeqCst), 1);
    assert_eq!(ok_hits.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn relay_retries_after_dispatcher_failure() {
    let db = MemoryDatabase::new();
    let store = MemoryOutboxStore::new(db.clone());
    let hits = Arc::new(AtomicUsize::new(0));
    let fail_once = Arc::new(AtomicUsize::new(1));

    struct FailOnce {
        hits: Arc<AtomicUsize>,
        remaining: Arc<AtomicUsize>,
    }
    impl EventHandler for FailOnce {
        fn handle<'a>(&'a self, _: &'a EventEnvelope) -> forge_events::EventFuture<'a, ()> {
            Box::pin(async move {
                self.hits.fetch_add(1, Ordering::SeqCst);
                if self.remaining.fetch_sub(1, Ordering::SeqCst) > 0 {
                    Err(EventError::Publish("retryable".into()))
                } else {
                    Ok(())
                }
            })
        }
    }

    let mut dispatcher = EventDispatcher::default();
    dispatcher.subscribe(
        "demo.retry",
        Arc::new(FailOnce {
            hits: hits.clone(),
            remaining: fail_once,
        }),
    );
    let relay = OutboxRelay::new(store.clone(), dispatcher);

    let mut tx = db.begin();
    store
        .append_in(
            &tx,
            EventEnvelope::new(TenantScope::Global, "demo.retry", json!({})).with_id("e-retry"),
        )
        .await
        .unwrap();
    tx.commit().await.unwrap();

    let first = relay.publish_batch(10).await.unwrap();
    assert_eq!(first.failed, 1);
    assert_eq!(hits.load(Ordering::SeqCst), 1);

    let second = relay.publish_batch(10).await.unwrap();
    assert_eq!(second.published, 1);
    assert_eq!(hits.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn run_forever_stops_on_cancellation_without_busy_loop() {
    let db = MemoryDatabase::new();
    let store = MemoryOutboxStore::new(db);
    let dispatcher = EventDispatcher::default();
    let relay = OutboxRelay::new(store, dispatcher);
    let cancel = Cancellation::new();
    let cancel2 = cancel.clone();

    let started = Instant::now();
    let handle = tokio::spawn(async move {
        relay
            .run_forever(10, Duration::from_millis(50), cancel2)
            .await
    });
    tokio::time::sleep(Duration::from_millis(30)).await;
    cancel.cancel();
    handle.await.expect("join");
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "must exit promptly on cancel"
    );
}
