//! Trusted per-execution tenant context (ADR-031).
//!
//! HTTP middleware and job workers wrap the request/handler future in a
//! `TenantContext`. Persistence adapters (audit, RLS GUC, tenant-prefixed
//! storage) read it instead of trusting call arguments.

use crate::core::TenantId;
use std::future::Future;

tokio::task_local! {
    static CURRENT_TENANT: TenantContext;
    static CURRENT_TENANT_PRODUCT: TenantProductScope;
}

/// Trusted tenant-product execution scope (design 2026-12-18).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TenantProductScope {
    pub tenant_id: TenantId,
    pub tenant_product_id: String,
}

impl TenantProductScope {
    pub fn new(tenant_id: TenantId, tenant_product_id: impl Into<String>) -> Result<Self, String> {
        let tenant_product_id = tenant_product_id.into();
        let trimmed = tenant_product_id.trim();
        if trimmed.is_empty() {
            return Err("tenant_product_id required".into());
        }
        Ok(Self {
            tenant_id,
            tenant_product_id: trimmed.to_string(),
        })
    }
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

pub async fn with_tenant_product<F: Future>(
    scope: TenantProductScope,
    future: F,
) -> F::Output {
    CURRENT_TENANT_PRODUCT.scope(scope, future).await
}

pub fn current_tenant_product() -> Option<TenantProductScope> {
    CURRENT_TENANT_PRODUCT.try_with(Clone::clone).ok()
}

pub fn current_tenant_product_id() -> Option<String> {
    current_tenant_product().map(|scope| scope.tenant_product_id)
}

pub fn require_tenant_product_id() -> Result<String, String> {
    current_tenant_product_id().ok_or_else(|| "tenant_product_required".to_string())
}
