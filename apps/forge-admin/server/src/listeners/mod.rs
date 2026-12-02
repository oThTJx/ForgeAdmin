//! Host event listeners.

use crate::events;
use forge_events::{EventDispatcher, EventEnvelope, EventHandler};
use std::sync::Arc;

/// Logs outbox deliveries for demo observability (idempotent / retry-safe).
pub struct TracingEventHandler;

impl EventHandler for TracingEventHandler {
    fn handle<'a>(&'a self, event: &'a EventEnvelope) -> forge_events::EventFuture<'a, ()> {
        Box::pin(async move {
            tracing::info!(
                event_id = %event.id,
                topic = %event.name,
                "outbox event delivered"
            );
            Ok(())
        })
    }
}

/// Register default host listeners on `dispatcher` (order preserved).
pub fn register_default(dispatcher: &mut EventDispatcher) {
    let tracing_handler: Arc<dyn EventHandler> = Arc::new(TracingEventHandler);
    for topic in events::order_topics() {
        dispatcher.subscribe(*topic, tracing_handler.clone());
    }
}
