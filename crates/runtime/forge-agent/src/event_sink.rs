//! Durable-first event sink for the agent driver.

use forge_contracts::agent::{AgentContractError, AgentContractResult, AgentStreamEvent};
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};

pub trait AgentEventSink: Send + Sync {
    fn emit<'a>(
        &'a self,
        event: AgentStreamEvent,
    ) -> Pin<Box<dyn Future<Output = AgentContractResult<()>> + Send + 'a>>;
}

/// In-memory sink used by tests and local drivers.
#[derive(Clone, Default)]
pub struct MemoryEventSink {
    events: Arc<Mutex<Vec<AgentStreamEvent>>>,
}

impl MemoryEventSink {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn events(&self) -> Vec<AgentStreamEvent> {
        self.events.lock().expect("poison").clone()
    }
}

impl AgentEventSink for MemoryEventSink {
    fn emit<'a>(
        &'a self,
        event: AgentStreamEvent,
    ) -> Pin<Box<dyn Future<Output = AgentContractResult<()>> + Send + 'a>> {
        Box::pin(async move {
            self.events
                .lock()
                .map_err(|_| AgentContractError::Message("poison".into()))?
                .push(event);
            Ok(())
        })
    }
}
