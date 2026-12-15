//! Default commission hook installed by the distribution module itself.

use forge_module_distribution_api::DistributionHook;

/// Keep the configured base bps unchanged.
pub struct DefaultCommissionHook;

impl DistributionHook for DefaultCommissionHook {
    fn code(&self) -> &'static str {
        "distribution.default"
    }

    fn commission_bps(&self, _total_cents: i64, base_bps: u32) -> u32 {
        base_bps
    }
}
