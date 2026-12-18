//! Exact-topic event fanout for outbox relay publishers.

use crate::error::{EventError, EventResult};
use crate::outbox::{EventPublisher, OutboxFutureResult};
use forge_contracts::capability::TenantScope;
use forge_contracts::events::EventEnvelope;
use forge_kernel::core::{with_tenant, with_tenant_product, TenantContext, TenantProductScope};
use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

pub type EventFuture<'a, T> = Pin<Box<dyn Future<Output = EventResult<T>> + Send + 'a>>;

/// Application listener invoked for one outbox event.
pub trait EventHandler: Send + Sync {
    fn handle<'a>(&'a self, event: &'a EventEnvelope) -> EventFuture<'a, ()>;
}

/// Exact-topic dispatcher. Duplicate subscriptions intentionally fan out twice.
#[derive(Default, Clone)]
pub struct EventDispatcher {
    handlers: HashMap<String, Vec<Arc<dyn EventHandler>>>,
}

impl EventDispatcher {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn subscribe(&mut self, topic: impl Into<String>, handler: Arc<dyn EventHandler>) {
        self.handlers.entry(topic.into()).or_default().push(handler);
    }
}

impl EventPublisher for EventDispatcher {
    fn publish<'a>(&'a self, event: &'a EventEnvelope) -> OutboxFutureResult<'a, ()> {
        Box::pin(async move {
            let Some(handlers) = self.handlers.get(event.name.as_str()) else {
                return Ok(());
            };
            let mut first_err: Option<EventError> = None;
            let tenant_context = match &event.tenant {
                TenantScope::Tenant(id) => TenantContext::Tenant(id.clone()),
                TenantScope::Global => TenantContext::Global,
            };
            let product_scope = match (&event.tenant, &event.tenant_product_id) {
                (TenantScope::Tenant(id), Some(product_id)) => Some(TenantProductScope {
                    tenant_id: id.clone(),
                    tenant_product_id: product_id.clone(),
                }),
                _ => None,
            };
            for handler in handlers {
                let result = with_tenant(tenant_context.clone(), async {
                    match product_scope.clone() {
                        Some(scope) => with_tenant_product(scope, handler.handle(event)).await,
                        None => handler.handle(event).await,
                    }
                })
                .await;
                if let Err(err) = result {
                    if first_err.is_none() {
                        first_err = Some(err);
                    }
                }
            }
            match first_err {
                Some(err) => Err(err),
                None => Ok(()),
            }
        })
    }
}
