//! Exact-topic event fanout for outbox relay publishers.

use crate::error::{EventError, EventResult};
use crate::outbox::{EventPublisher, OutboxFutureResult};
use forge_contracts::events::EventEnvelope;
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
        self.handlers
            .entry(topic.into())
            .or_default()
            .push(handler);
    }
}

impl EventPublisher for EventDispatcher {
    fn publish<'a>(&'a self, event: &'a EventEnvelope) -> OutboxFutureResult<'a, ()> {
        Box::pin(async move {
            let Some(handlers) = self.handlers.get(event.name.as_str()) else {
                return Ok(());
            };
            let mut first_err: Option<EventError> = None;
            for handler in handlers {
                if let Err(err) = handler.handle(event).await {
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
