//! Transactional outbox store and relay.

use crate::error::{EventError, EventResult};
use forge_contracts::events::EventEnvelope;
use forge_data::{
    Executor, MemoryDatabase, OutboxAppender, OutboxFuture, PendingEvent, Statement, Transaction,
    Value,
};
use serde_json::{json, Value as JsonValue};
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};

pub type OutboxFutureResult<'a, T> = Pin<Box<dyn Future<Output = EventResult<T>> + Send + 'a>>;

/// Result of one relay batch.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OutboxPublishReport {
    pub claimed: usize,
    pub published: usize,
    pub failed: usize,
    pub already_published: usize,
}

/// Durable outbox append + claim API.
pub trait OutboxStore: Send + Sync {
    fn append_in<'a>(
        &'a self,
        tx: &'a dyn Transaction,
        event: EventEnvelope,
    ) -> OutboxFutureResult<'a, ()>;

    fn claim_batch(&self, limit: usize) -> OutboxFutureResult<'_, Vec<EventEnvelope>>;

    fn mark_published<'a>(&'a self, ids: &'a [String]) -> OutboxFutureResult<'a, ()>;

    fn mark_failed<'a>(&'a self, id: &'a str, error: &'a str) -> OutboxFutureResult<'a, ()>;
}

/// Downstream consumer acknowledgement.
pub trait EventPublisher: Send + Sync {
    fn publish<'a>(&'a self, event: &'a EventEnvelope) -> OutboxFutureResult<'a, ()>;
}

/// Claims pending outbox rows and publishes them.
pub struct OutboxRelay<S, P> {
    store: S,
    publisher: P,
}

impl<S, P> OutboxRelay<S, P>
where
    S: OutboxStore,
    P: EventPublisher,
{
    pub fn new(store: S, publisher: P) -> Self {
        Self { store, publisher }
    }

    /// Claim/publish loop until `cancel` fires. Sleeps `idle` when a batch is empty.
    pub async fn run_forever(
        &self,
        batch: usize,
        idle: std::time::Duration,
        cancel: forge_kernel::core::Cancellation,
    ) {
        let batch = batch.max(1);
        while !cancel.is_cancelled() {
            match self.publish_batch(batch).await {
                Ok(report) if report.claimed == 0 => {
                    tokio::select! {
                        _ = cancel.cancelled() => break,
                        _ = tokio::time::sleep(idle) => {}
                    }
                }
                Ok(_) => {
                    // More work may be pending; loop immediately.
                }
                Err(err) => {
                    tracing::warn!(error = %err, "outbox relay batch failed");
                    tokio::select! {
                        _ = cancel.cancelled() => break,
                        _ = tokio::time::sleep(idle) => {}
                    }
                }
            }
        }
    }

    pub async fn publish_batch(&self, limit: usize) -> EventResult<OutboxPublishReport> {
        let batch = self.store.claim_batch(limit).await?;
        let mut report = OutboxPublishReport {
            claimed: batch.len(),
            ..OutboxPublishReport::default()
        };
        let mut published_ids = Vec::new();
        for event in batch {
            match self.publisher.publish(&event).await {
                Ok(()) => {
                    published_ids.push(event.id.clone());
                    report.published += 1;
                }
                Err(EventError::Publish(msg)) if msg == "already_published" => {
                    published_ids.push(event.id.clone());
                    report.already_published += 1;
                }
                Err(err) => {
                    let _ = self.store.mark_failed(&event.id, &err.to_string()).await;
                    report.failed += 1;
                }
            }
        }
        if !published_ids.is_empty() {
            self.store.mark_published(&published_ids).await?;
        }
        Ok(report)
    }
}

/// In-memory outbox backed by [`MemoryDatabase`] keys `outbox:{id}`.
#[derive(Clone)]
pub struct MemoryOutboxStore {
    db: MemoryDatabase,
}

impl MemoryOutboxStore {
    pub fn new(db: MemoryDatabase) -> Self {
        Self { db }
    }

    pub fn shared(db: MemoryDatabase) -> Arc<Self> {
        Arc::new(Self::new(db))
    }

    fn row_key(id: &str) -> String {
        format!("outbox:{id}")
    }

    fn encode(event: &EventEnvelope, status: &str) -> JsonValue {
        json!({
            "status": status,
            "event": event.to_json(),
            "last_error": null,
        })
    }

    fn decode_event(row: &forge_data::Row) -> Option<(String, EventEnvelope)> {
        let status = match row.get("status") {
            Some(Value::String(s)) => s.as_str(),
            _ => return None,
        };
        if status != "pending" && status != "claimed" {
            return None;
        }
        let event_json = match row.get("event") {
            Some(Value::Json(v)) => v.clone(),
            _ => return None,
        };
        let event: EventEnvelope = serde_json::from_value(event_json).ok()?;
        Some((status.to_string(), event))
    }
}

impl OutboxStore for MemoryOutboxStore {
    fn append_in<'a>(
        &'a self,
        tx: &'a dyn Transaction,
        event: EventEnvelope,
    ) -> OutboxFutureResult<'a, ()> {
        Box::pin(async move {
            tx.execute(Statement::new(
                "INSERT",
                vec![
                    Value::String(Self::row_key(&event.id)),
                    Value::Json(Self::encode(&event, "pending")),
                ],
            ))
            .await?;
            Ok(())
        })
    }

    fn claim_batch(&self, limit: usize) -> OutboxFutureResult<'_, Vec<EventEnvelope>> {
        Box::pin(async move {
            let rows = self.db.fetch_all(Statement::new("LIST", vec![])).await?;
            let mut pending = Vec::new();
            for row in rows {
                let Some(id) = row.get("id").and_then(|v| match v {
                    Value::String(s) if s.starts_with("outbox:") => Some(s.clone()),
                    _ => None,
                }) else {
                    continue;
                };
                let Some((status, mut event)) = Self::decode_event(&row) else {
                    continue;
                };
                if status != "pending" {
                    continue;
                }
                event.attempt = event.attempt.saturating_add(1);
                self.db
                    .execute(Statement::new(
                        "INSERT",
                        vec![
                            Value::String(id),
                            Value::Json(Self::encode(&event, "claimed")),
                        ],
                    ))
                    .await?;
                pending.push(event);
                if pending.len() >= limit {
                    break;
                }
            }
            Ok(pending)
        })
    }

    fn mark_published<'a>(&'a self, ids: &'a [String]) -> OutboxFutureResult<'a, ()> {
        Box::pin(async move {
            for id in ids {
                let key = Self::row_key(id);
                if let Some(row) = self
                    .db
                    .fetch_one(Statement::new("GET", vec![Value::String(key.clone())]))
                    .await?
                {
                    let mut event = match Self::decode_event(&row) {
                        Some((_, e)) => e,
                        None => continue,
                    };
                    // Keep attempt as claimed.
                    self.db
                        .execute(Statement::new(
                            "INSERT",
                            vec![
                                Value::String(key),
                                Value::Json(Self::encode(&event, "published")),
                            ],
                        ))
                        .await?;
                    let _ = &mut event;
                }
            }
            Ok(())
        })
    }

    fn mark_failed<'a>(&'a self, id: &'a str, error: &'a str) -> OutboxFutureResult<'a, ()> {
        Box::pin(async move {
            let key = Self::row_key(id);
            if let Some(row) = self
                .db
                .fetch_one(Statement::new("GET", vec![Value::String(key.clone())]))
                .await?
            {
                if let Some((_, event)) = Self::decode_event(&row) {
                    let mut body = Self::encode(&event, "pending");
                    if let Some(obj) = body.as_object_mut() {
                        obj.insert("last_error".into(), json!(error));
                    }
                    self.db
                        .execute(Statement::new(
                            "INSERT",
                            vec![Value::String(key), Value::Json(body)],
                        ))
                        .await?;
                }
            }
            Ok(())
        })
    }
}

/// Adapts [`OutboxStore`] to the Admin [`OutboxAppender`] surface.
pub struct OutboxAppenderAdapter<S> {
    store: Arc<S>,
}

impl<S: OutboxStore> OutboxAppenderAdapter<S> {
    pub fn new(store: Arc<S>) -> Self {
        Self { store }
    }
}

impl<S: OutboxStore> OutboxAppender for OutboxAppenderAdapter<S> {
    fn append_in<'a>(
        &'a self,
        tx: &'a dyn Transaction,
        event: PendingEvent,
    ) -> OutboxFuture<'a, ()> {
        Box::pin(async move {
            let envelope = EventEnvelope::new(event.tenant, event.topic, event.payload)
                .with_id(event.id)
                .version(1);
            let envelope = match event.tenant_product_id {
                Some(id) => envelope.with_tenant_product_id(id),
                None => envelope,
            };
            self.store
                .append_in(tx, envelope)
                .await
                .map_err(|e| forge_data::DataError::Message(e.to_string()))
        })
    }
}

/// Test publisher that records acks and can simulate failures / duplicates.
#[derive(Default)]
pub struct RecordingPublisher {
    published: Mutex<Vec<String>>,
    fail_ids: Mutex<Vec<String>>,
}

impl RecordingPublisher {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn shared() -> Arc<Self> {
        Arc::new(Self::new())
    }

    pub fn fail_next(&self, id: impl Into<String>) {
        self.fail_ids.lock().expect("poison").push(id.into());
    }

    pub fn published_ids(&self) -> Vec<String> {
        self.published.lock().expect("poison").clone()
    }
}

impl EventPublisher for RecordingPublisher {
    fn publish<'a>(&'a self, event: &'a EventEnvelope) -> OutboxFutureResult<'a, ()> {
        Box::pin(async move {
            {
                let mut fails = self.fail_ids.lock().expect("poison");
                if let Some(pos) = fails.iter().position(|id| id == &event.id) {
                    fails.remove(pos);
                    return Err(EventError::Publish(format!("forced fail {}", event.id)));
                }
            }
            let mut published = self.published.lock().expect("poison");
            if published.iter().any(|id| id == &event.id) {
                return Err(EventError::Publish("already_published".into()));
            }
            published.push(event.id.clone());
            Ok(())
        })
    }
}

impl EventPublisher for Arc<RecordingPublisher> {
    fn publish<'a>(&'a self, event: &'a EventEnvelope) -> OutboxFutureResult<'a, ()> {
        (**self).publish(event)
    }
}
