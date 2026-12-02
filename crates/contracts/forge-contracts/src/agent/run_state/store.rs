//! Durable Agent run store contract.

use std::future::Future;
use std::pin::Pin;

use super::super::error::AgentContractResult;
use super::AgentRunState;

pub type AgentStoreFuture<'a, T> =
    Pin<Box<dyn Future<Output = AgentContractResult<T>> + Send + 'a>>;

/// Persist and load versioned [`AgentRunState`] envelopes.
pub trait AgentRunStore: Send + Sync {
    fn save<'a>(&'a self, state: &'a AgentRunState) -> AgentStoreFuture<'a, ()>;
    fn load<'a>(&'a self, run_id: &'a str) -> AgentStoreFuture<'a, Option<AgentRunState>>;
    fn delete<'a>(&'a self, run_id: &'a str) -> AgentStoreFuture<'a, ()>;
}
