//! Optional namespaced cache facade with an in-memory store.
//!
//! Cache is never authority for identity, status, permissions, or sessions.

mod cache;
mod memory;

pub use cache::Cache;
pub use memory::MemoryCacheStore;
