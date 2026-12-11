//! Host event listeners.

use crate::events;
#[cfg(feature = "module-payment")]
use forge_events::EventError;
use forge_events::{EventDispatcher, EventEnvelope, EventHandler};
#[cfg(feature = "module-payment")]
use forge_jobs::JobEnvelope;
use forge_jobs::JobQueue;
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

#[cfg(feature = "module-payment")]
struct PaymentSettledHandler {
    jobs: Arc<dyn JobQueue>,
}

#[cfg(feature = "module-payment")]
impl EventHandler for PaymentSettledHandler {
    fn handle<'a>(&'a self, event: &'a EventEnvelope) -> forge_events::EventFuture<'a, ()> {
        Box::pin(async move {
            let job = JobEnvelope::new(
                forge_module_payment::JOB_PAYMENT_SETTLED,
                event.payload.clone(),
            );
            let options = forge_jobs::EnqueueOptions::new()
                .unique_key(format!("payment.settled:{}", event.id));
            self.jobs
                .enqueue_with(job, options)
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
    #[cfg(feature = "module-payment")]
    {
        dispatcher.subscribe(events::PAYMENT_SETTLED, tracing_handler);
        dispatcher.subscribe(
            events::PAYMENT_SETTLED,
            Arc::new(PaymentSettledHandler { jobs }),
        );
    }
    #[cfg(not(feature = "module-payment"))]
    let _ = jobs;
}

#[cfg(all(test, feature = "module-payment"))]
mod tests {
    use super::*;
    use forge_events::EventPublisher;
    use forge_jobs::{JobQueue, MemoryJobQueue};
    use serde_json::json;

    #[tokio::test]
    async fn payment_settled_event_enqueues_settlement_job() {
        let queue = Arc::new(MemoryJobQueue::new());
        let mut dispatcher = EventDispatcher::new();
        register_default(&mut dispatcher, queue.clone());
        let event = EventEnvelope::new(
            "payment.settled",
            json!({
                "tenant_id": "acme",
                "attempt_id": "pay_1",
                "source": "orders",
                "payable_id": "order_1"
            }),
        );

        dispatcher.publish(&event).await.unwrap();
        let job = queue.dequeue().await.unwrap().expect("settlement job");

        assert_eq!(job.envelope.name, forge_module_payment::JOB_PAYMENT_SETTLED);
        assert_eq!(job.envelope.payload["attempt_id"], "pay_1");
    }
}
