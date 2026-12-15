//! Mall transactional outbox staging. The envelope is the tenant authority;
//! business payloads never carry a tenant field.

use forge_contracts::capability::TenantScope;

use crate::commerce::{CommerceError, CommerceResult};

#[cfg(feature = "postgres")]
use forge_contracts::events::EventEnvelope;

#[cfg(feature = "postgres")]
fn tenant_columns(tenant: &TenantScope) -> (&'static str, Option<&str>) {
    match tenant {
        TenantScope::Tenant(id) => ("tenant", Some(id.as_str())),
        TenantScope::Global => ("global", None),
        TenantScope::SingleTenant => ("single_tenant", None),
    }
}

pub(crate) fn tenant_scope(raw: Option<&str>) -> CommerceResult<TenantScope> {
    TenantScope::from_raw(raw).map_err(CommerceError::Invalid)
}

#[cfg(feature = "postgres")]
pub(crate) async fn append_event(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    event: &EventEnvelope,
) -> CommerceResult<()> {
    let trace = serde_json::to_value(&event.trace_context)
        .map_err(|e| CommerceError::Storage(e.to_string()))?;
    let (tenant_scope, tenant_id) = tenant_columns(&event.tenant);
    sqlx::query(
        "INSERT INTO forge_outbox
            (id, name, version, occurred_at_ms, tenant_scope, tenant_id, actor,
             trace_context, payload, attempt, status)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,'pending')
         ON CONFLICT (id) DO NOTHING",
    )
    .bind(&event.id)
    .bind(&event.name)
    .bind(event.version as i32)
    .bind(event.occurred_at_ms as i64)
    .bind(tenant_scope)
    .bind(tenant_id)
    .bind(&event.actor)
    .bind(trace)
    .bind(&event.payload)
    .bind(event.attempt as i32)
    .execute(&mut **tx)
    .await
    .map_err(|e| CommerceError::Storage(e.to_string()))?;
    Ok(())
}
