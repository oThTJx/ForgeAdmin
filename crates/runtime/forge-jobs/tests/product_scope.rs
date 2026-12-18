//! Product context propagation through events, outbox and job execution.

use forge_contracts::capability::TenantScope;
use forge_jobs::{
    JobDefinition, JobEnvelope, JobFuture, JobHandler, JobInvokeContext, JobOutcome, JobPrincipal,
    JobQueue, JobRegistry, JobWorker, MemoryJobQueue,
};
use forge_kernel::core::{
    current_tenant_product_id, with_tenant, with_tenant_product, TenantContext, TenantId,
    TenantProductScope,
};
use serde_json::json;
use std::sync::{Arc, Mutex};

fn tenant_id() -> TenantId {
    TenantId::new("acme").expect("tenant")
}

async fn in_product<F: std::future::Future>(fut: F) -> F::Output {
    let id = tenant_id();
    let product = TenantProductScope {
        tenant_id: id.clone(),
        tenant_product_id: "acme:mall".into(),
    };
    with_tenant_product(product, with_tenant(TenantContext::Tenant(id), fut)).await
}

#[tokio::test]
async fn envelopes_stamp_current_product_context() {
    let event = in_product(async {
        forge_contracts::events::EventEnvelope::new(
            TenantScope::Tenant(tenant_id()),
            "mall.order.paid",
            json!({}),
        )
    })
    .await;
    assert_eq!(event.tenant_product_id.as_deref(), Some("acme:mall"));

    let pending = in_product(async {
        forge_contracts::data::PendingEvent::new(
            TenantScope::Tenant(tenant_id()),
            "mall.order.paid",
            json!({}),
        )
    })
    .await;
    assert_eq!(pending.tenant_product_id.as_deref(), Some("acme:mall"));

    let job = in_product(async {
        JobEnvelope::new(
            TenantScope::Tenant(tenant_id()),
            "mall.settle",
            json!({}),
        )
    })
    .await;
    assert_eq!(job.tenant_product_id.as_deref(), Some("acme:mall"));
}

#[tokio::test]
async fn worker_restores_product_context_for_handler() {
    struct Capture(Arc<Mutex<Option<String>>>);
    impl JobHandler for Capture {
        fn invoke<'a>(&'a self, ctx: JobInvokeContext<'a>) -> JobFuture<'a> {
            let seen = self.0.clone();
            Box::pin(async move {
                *seen.lock().unwrap() = current_tenant_product_id();
                assert_eq!(ctx.tenant_product_id.as_deref(), Some("acme:mall"));
                Ok(json!("ok"))
            })
        }
    }

    let seen = Arc::new(Mutex::new(None));
    let mut registry = JobRegistry::new();
    registry
        .register(JobDefinition::new("mall.settle"), Arc::new(Capture(seen.clone())))
        .expect("register");
    let queue = Arc::new(MemoryJobQueue::new());
    let mut envelope = JobEnvelope::new(
        TenantScope::Tenant(tenant_id()),
        "mall.settle",
        json!({}),
    );
    envelope.tenant_product_id = Some("acme:mall".into());
    queue.enqueue(envelope).await.expect("enqueue");
    let worker = JobWorker::new(registry, queue);
    let outcome = worker
        .run_once(&JobPrincipal::anonymous())
        .await
        .expect("run")
        .clone();
    assert_eq!(outcome, JobOutcome::Succeeded);
    assert_eq!(seen.lock().unwrap().as_deref(), Some("acme:mall"));
}
