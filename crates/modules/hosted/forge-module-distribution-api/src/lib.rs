//! Distribution contract surface. Other modules may depend on this crate only.

mod catalog;
mod level;
mod network;
mod region;
pub use catalog::*;
pub use level::*;
pub use network::*;
pub use region::*;

use forge_kernel::module::HookSet;
use std::sync::Arc;
use thiserror::Error;

pub const MODULE_ID: &str = "forge.module.distribution";
/// Governed metric id (commission ledger sum).
pub const METRIC_COMMISSION: &str = "distribution.commission";
/// Default first-tier bps when a tenant has no rule row yet.
pub const DEFAULT_BASE_BPS: u32 = 1000;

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
