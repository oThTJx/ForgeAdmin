//! Mall transactional outbox staging. The envelope is the tenant authority;
//! business payloads never carry a tenant field.

use forge_contracts::capability::TenantScope;

use crate::commerce::{CommerceError, CommerceResult};

#[cfg(feature = "postgres")]
use forge_contracts::events::EventEnvelope;

pub(crate) fn tenant_scope(raw: Option<&str>) -> CommerceResult<TenantScope> {
    TenantScope::from_raw(raw).map_err(CommerceError::Invalid)
}

#[cfg(feature = "postgres")]
pub(crate) async fn append_event(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    event: &EventEnvelope,
) -> CommerceResult<()> {
    forge_data_postgres::append_event_sqlx(tx, event)
        .await
        .map_err(|e| CommerceError::Storage(e.to_string()))
}
