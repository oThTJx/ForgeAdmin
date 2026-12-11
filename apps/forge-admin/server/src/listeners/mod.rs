//! Host event listeners.

use crate::events;
use forge_events::{EventDispatcher, EventEnvelope, EventError, EventHandler};
use forge_jobs::{
    parse_enqueue_request, JobQueue, TOPIC_JOB_ENQUEUE_REQUESTED,
};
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

struct JobEnqueueRequestedHandler {
    jobs: Arc<dyn JobQueue>,
}

impl EventHandler for JobEnqueueRequestedHandler {
    fn handle<'a>(&'a self, event: &'a EventEnvelope) -> forge_events::EventFuture<'a, ()> {
        Box::pin(async move {
            let request = parse_enqueue_request(event)
                .map_err(|error| EventError::Message(error.to_string()))?;
            let (envelope, options) = request.into_enqueue();
            self.jobs
                .enqueue_with(envelope, options)
                .await
                .map(|_| ())
                .map_err(|error| EventError::Message(error.to_string()))
        })
    }
}

/// Register default host listeners on `dispatcher` (order preserved).
pub fn register_default(dispatcher: &mut EventDispatcher, jobs: Arc<dyn JobQueue>) {
    let tracing_handler: Arc<dyn EventHandler> = Arc::new(TracingEventHandler);
    for topic in events::order_topics() {
        dispatcher.subscribe(*topic, tracing_handler.clone());
    }
    dispatcher.subscribe(
        TOPIC_JOB_ENQUEUE_REQUESTED,
        Arc::new(JobEnqueueRequestedHandler { jobs }),
    );
    #[cfg(feature = "module-payment")]
    {
        dispatcher.subscribe(events::PAYMENT_SETTLED, tracing_handler);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge_events::EventPublisher;
    use forge_jobs::{enqueue_requested_event, JobEnqueueRequest, JobQueue, MemoryJobQueue};
    use serde_json::json;

    #[tokio::test]
    async fn job_enqueue_requested_enqueues_once_per_unique_key() {
        let queue = Arc::new(MemoryJobQueue::new());
        let mut dispatcher = EventDispatcher::new();
        register_default(&mut dispatcher, queue.clone());

        let event = enqueue_requested_event(JobEnqueueRequest {
            name: "demo.echo".into(),
            payload: json!({"n": 1}),
            unique_key: "demo:1".into(),
            priority: 0,
            available_at_ms: None,
            actor: None,
            trace_context: None,
            schedule_id: None,
            enqueue_id: None,
        })
        .unwrap();

        dispatcher.publish(&event).await.unwrap();
        dispatcher.publish(&event).await.unwrap();

        let first = queue.dequeue().await.unwrap().expect("job");
        assert_eq!(first.envelope.name, "demo.echo");
        assert!(queue.dequeue().await.unwrap().is_none());
    }

    #[cfg(feature = "module-payment")]
    #[tokio::test]
    async fn payment_settled_domain_event_no_longer_enqueues_job() {
        let queue = Arc::new(MemoryJobQueue::new());
        let mut dispatcher = EventDispatcher::new();
        register_default(&mut dispatcher, queue.clone());
        let event = EventEnvelope::new(
            "payment.settled",
            json!({
                "attempt_id": "pay_1",
                "tenant_id": "acme",
                "source": "orders",
                "payable_id": "o1"
            }),
        );
        dispatcher.publish(&event).await.unwrap();
        assert!(queue.dequeue().await.unwrap().is_none());
    }
}
