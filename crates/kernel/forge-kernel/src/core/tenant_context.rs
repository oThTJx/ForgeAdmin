//! Trusted per-execution tenant context (ADR-031).
//!
//! HTTP middleware and job workers wrap the request/handler future in a
//! `TenantContext`. Persistence adapters (audit, RLS GUC, tenant-prefixed
//! storage) read it instead of trusting call arguments.

use crate::core::TenantId;
use std::future::Future;

tokio::task_local! {
    static CURRENT_TENANT: TenantContext;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TenantContext {
    Tenant(TenantId),
    /// Platform context; only allowlisted global operations may use it.
    Global,
}

impl TenantContext {
    pub fn tenant_id(&self) -> Option<&TenantId> {
        match self {
            Self::Tenant(id) => Some(id),
            Self::Global => None,
        }
    }
}

pub async fn with_tenant<F: Future>(context: TenantContext, future: F) -> F::Output {
    CURRENT_TENANT.scope(context, future).await
}

pub fn current_tenant() -> Option<TenantContext> {
    CURRENT_TENANT.try_with(Clone::clone).ok()
}

pub fn current_tenant_id() -> Option<TenantId> {
    current_tenant().and_then(|context| match context {
        TenantContext::Tenant(id) => Some(id),
        TenantContext::Global => None,
    })
}
