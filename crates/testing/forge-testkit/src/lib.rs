//! Platform testkit: in-memory app harness, fake clock, and event traces.
//!
//! Optional features re-export existing in-memory providers from runtime crates
//! (`web`, `data`, `auth`, `agent`) — they do not invent parallel fakes.

mod app;
mod time;
mod trace;

pub use app::{TestApp, TestAppBuilder, TestAppError};
pub use time::TestClock;
pub use trace::{TestTrace, TraceEvent};

#[cfg(feature = "web")]
pub mod web {
    pub use forge_web_axum::MemoryIdempotencyStore;
}

#[cfg(feature = "data")]
pub mod data {
    pub use forge_data::{MemoryDatabase, MemoryMigrationStore};
}

#[cfg(feature = "auth")]
pub mod auth {
    pub use forge_auth::{MemoryLoginAttemptStore, MemorySessionStore, MemoryUserDirectory};
}

#[cfg(feature = "agent")]
pub mod agent {
    pub use forge_agent::{MemoryCheckpointer, MemoryTrace};
}
