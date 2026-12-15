//! Host event listeners.

use crate::events;
use forge_events::{EventDispatcher, EventEnvelope, EventError, EventHandler};
use forge_jobs::{
    parse_enqueue_request, JobEnqueueRequest, JobQueue, TOPIC_JOB_ENQUEUE_REQUESTED,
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

struct CommerceOrderJobHandler {
    jobs: Arc<dyn JobQueue>,
    enabled: bool,
    job: &'static str,
}

impl EventHandler for CommerceOrderJobHandler {
    fn handle<'a>(&'a self, event: &'a EventEnvelope) -> forge_events::EventFuture<'a, ()> {
        Box::pin(async move {
            if !self.enabled {
                return Ok(());
            }
            let request = JobEnqueueRequest {
                tenant: event.tenant.clone(),
                name: self.job.to_string(),
                payload: event.payload.clone(),
                unique_key: format!("{}:{}", event.name, event.id),
                priority: 0,
                available_at_ms: None,
                actor: None,
                trace_context: None,
                schedule_id: None,
                enqueue_id: None,
            };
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
pub fn register_default(
    dispatcher: &mut EventDispatcher,
    jobs: Arc<dyn JobQueue>,
    commerce_jobs_enabled: bool,
) {
    dispatcher.subscribe(
        TOPIC_JOB_ENQUEUE_REQUESTED,
        Arc::new(JobEnqueueRequestedHandler { jobs: jobs.clone() }),
    );
    #[cfg(feature = "module-distribution")]
    {
        dispatcher.subscribe(
            "commerce.order.settled",
            Arc::new(CommerceOrderJobHandler {
                jobs: jobs.clone(),
                enabled: commerce_jobs_enabled,
                job: "distribution.accrue_order",
            }),
        );
        dispatcher.subscribe(
            "commerce.order.refunded",
            Arc::new(CommerceOrderJobHandler {
                jobs: jobs.clone(),
                enabled: commerce_jobs_enabled,
                job: "distribution.reverse_order",
            }),
        );
    }
    #[cfg(not(feature = "module-distribution"))]
    let _ = commerce_jobs_enabled;
    #[cfg(feature = "module-payment")]
    {
        let tracing_handler: Arc<dyn EventHandler> = Arc::new(TracingEventHandler);
        dispatcher.subscribe(events::PAYMENT_SETTLED, tracing_handler);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge_events::EventPublisher;
    use forge_jobs::{
        enqueue_requested_event, JobEnqueueRequest, JobQueue, MemoryJobQueue, TenantScope,
    };
    use serde_json::json;

    #[tokio::test]
    async fn job_enqueue_requested_enqueues_once_per_unique_key() {
        let queue = Arc::new(MemoryJobQueue::new());
        let mut dispatcher = EventDispatcher::new();
        register_default(&mut dispatcher, queue.clone(), false);

        let event = enqueue_requested_event(JobEnqueueRequest {
            tenant: TenantScope::Global,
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
        register_default(&mut dispatcher, queue.clone(), false);
        let event = EventEnvelope::new(
            forge_contracts::capability::TenantScope::Tenant(
                forge_contracts::kernel::core::TenantId::new("acme").unwrap(),
            ),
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
