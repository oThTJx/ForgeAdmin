//! Domain events and transactional outbox relay.

mod dispatcher;
mod error;
mod outbox;
pub mod webhook;
#[cfg(feature = "postgres")]
pub mod webhook_pg;

#[cfg(feature = "postgres")]
mod postgres;

pub use dispatcher::{EventDispatcher, EventFuture, EventHandler};
pub use error::{EventError, EventResult};
pub use forge_contracts::events::EventEnvelope;
pub use outbox::{
    EventPublisher, MemoryOutboxStore, OutboxAppenderAdapter, OutboxFutureResult,
    OutboxPublishReport, OutboxRelay, OutboxStore, RecordingPublisher,
};

#[cfg(feature = "postgres")]
pub use postgres::{PgOutboxStore, SCHEMA_SQL as PG_OUTBOX_SCHEMA_SQL};
