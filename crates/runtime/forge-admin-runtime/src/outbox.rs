//! Test double and re-exports for transactional outbox append.

use forge_data::{OutboxAppender, PendingEvent, Statement, Transaction, Value};
use std::sync::Mutex;

/// Records events in memory for unit tests (also persists via `tx` when given).
#[derive(Default)]
pub struct RecordingOutbox {
    events: Mutex<Vec<PendingEvent>>,
    fail_next: Mutex<bool>,
}

impl RecordingOutbox {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn shared() -> std::sync::Arc<Self> {
        std::sync::Arc::new(Self::new())
    }

    pub fn events(&self) -> Vec<PendingEvent> {
        self.events.lock().expect("poison").clone()
    }

    /// Force the next `append_in` to fail (for rollback tests).
    pub fn fail_next_append_in(&self) {
        *self.fail_next.lock().expect("poison") = true;
    }
}

impl OutboxAppender for RecordingOutbox {
    fn append_in<'a>(
        &'a self,
        tx: &'a dyn Transaction,
        event: PendingEvent,
    ) -> forge_data::OutboxFuture<'a, ()> {
        Box::pin(async move {
            if std::mem::take(&mut *self.fail_next.lock().expect("poison")) {
                return Err(forge_data::DataError::Message(
                    "forced outbox failure".into(),
                ));
            }
            // Stage a durable marker in the same transaction so rollback drops it.
            tx.execute(Statement::new(
                "INSERT",
                vec![
                    Value::String(format!("outbox:{}", event.id)),
                    Value::Json(serde_json::json!({
                        "topic": event.topic,
                        "payload": event.payload,
                    })),
                ],
            ))
            .await?;
            self.events.lock().expect("poison").push(event);
            Ok(())
        })
    }
}
