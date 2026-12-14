//! Distribution contract surface. Other modules may depend on this crate only.

mod network;
pub use network::*;

use forge_kernel::core::{IdempotencyKey, ModuleContext};
use forge_kernel::module::HookSet;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use thiserror::Error;

pub const MODULE_ID: &str = "forge.module.distribution";
pub const EVENT_ACCRUED_V1: &str = "distribution.accrued";
pub const EVENT_ACCRUED_VERSION: u32 = 1;
pub const DEFAULT_BASE_BPS: u32 = 1000;
/// Governed metric id (Plan 2 / 0.3 analytics seam).
pub const METRIC_COMMISSION: &str = "distribution.commission";

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum ApiError {
    #[error("forbidden")]
    Forbidden,
    #[error("not found")]
    NotFound,
    #[error("invalid: {0}")]
    Invalid(String),
    #[error("conflict: {0}")]
    Conflict(String),
    #[error("internal: {0}")]
    Internal(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DistributionPlan {
    pub buyer_id: String,
    pub total_cents: i64,
    pub commission_bps: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct AccrualId(pub String);

impl AccrualId {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for AccrualId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// Typed provider surface (same methods Capability invokers call).
pub trait DistributionService: Send + Sync {
    fn plan_for(
        &self,
        ctx: &ModuleContext,
        buyer_id: &str,
        total_cents: i64,
    ) -> Result<DistributionPlan, ApiError>;

    fn accrue(
        &self,
        ctx: &ModuleContext,
        key: &IdempotencyKey,
        order_id: &str,
        total_cents: i64,
    ) -> Result<AccrualId, ApiError>;
}

/// Pure policy hook: commission adjustment from inputs only (no IO).
pub trait DistributionHook: Send + Sync + 'static {
    fn code(&self) -> &'static str;
    fn priority(&self) -> i32 {
        0
    }
    fn commission_bps(&self, total_cents: i64, base_bps: u32) -> u32;
}

pub type DistributionHooks = HookSet<Arc<dyn DistributionHook>>;

/// Reject duplicate [`DistributionHook::code`] values (fail closed at startup).
pub fn assert_unique_hook_codes(hooks: &DistributionHooks) -> Result<(), ApiError> {
    let mut seen = std::collections::BTreeSet::new();
    for hook in hooks.iter() {
        let code = hook.code();
        if !seen.insert(code) {
            return Err(ApiError::Conflict(format!(
                "duplicate distribution hook code: `{code}`"
            )));
        }
    }
    Ok(())
}

/// Explicit public surface list for conformance (every id needs a binding).
pub trait DistributionSurface {
    fn capability_ids() -> &'static [&'static str];
}

/// Outbox payload schema for `distribution.accrued` v1 (lives in -api).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DistributionAccruedV1 {
    pub accrual_id: String,
    pub order_id: String,
    pub bps: u32,
    /// Isolation key when the host stamped `ModuleContext.tenant` (optional for legacy rows).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tenant_id: Option<String>,
}

/// Host handle so distribution consumers share the same provider instance.
#[derive(Clone)]
pub struct SharedDistributionService(pub Arc<dyn DistributionService>);
