//! Transactional outbox store + relay startup.

use crate::runtime;
use forge_data_postgres::PgDatabase;
use forge_events::{EventDispatcher, OutboxAppenderAdapter, OutboxRelay, PgOutboxStore};
use forge_jobs::JobQueue;
use forge_kernel::runtime::RuntimeRolePlan;
use std::sync::Arc;

pub struct OutboxBundle {
    pub store: Arc<PgOutboxStore>,
    pub appender: Arc<OutboxAppenderAdapter<PgOutboxStore>>,
}

pub fn build(
    db: &PgDatabase,
    role_plan: &RuntimeRolePlan,
    event_relay_batch: usize,
    role_runtime: &mut runtime::RoleRuntime,
    job_queue: Arc<dyn JobQueue>,
    commerce_jobs_enabled: bool,
) -> OutboxBundle {
    let outbox_store = Arc::new(PgOutboxStore::new(db));
    let mut dispatcher = EventDispatcher::new();
    crate::listeners::register_default(&mut dispatcher, job_queue, commerce_jobs_enabled);
    let relay = OutboxRelay::new((*outbox_store).clone(), dispatcher);
    runtime::start_outbox_relay(role_plan, relay, event_relay_batch, role_runtime);
    let appender = Arc::new(OutboxAppenderAdapter::new(outbox_store.clone()));
    OutboxBundle {
        store: outbox_store,
        appender,
    }
}
