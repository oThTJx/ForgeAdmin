//! Capability catalog preflight (after Contributions, before migrations/listeners).

use forge_compose::{
    preflight_capabilities, CapabilityCatalog, CapabilityObservation,
};
use forge_contracts::capability::CapabilityContribution;
use forge_kernel::core::ModuleId;
use forge_kernel::module::ModuleRegistration;

/// Markers that must stay false when capability preflight fails.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct SideEffectMarkers {
    pub migration: bool,
    pub listener: bool,
}

/// Collect Capability observations from the Contribution bag.
pub fn observations_from_registration(
    registration: &ModuleRegistration,
) -> Vec<CapabilityObservation> {
    let Some(contrib) = registration.contributions().get::<CapabilityContribution>() else {
        return Vec::new();
    };
    contrib
        .entries()
        .iter()
        .map(|e| CapabilityObservation {
            module_id: e.module_id.clone(),
            binding: e.binding.clone(),
        })
        .collect()
}

/// Run Capability catalog preflight for the registered Modules.
pub fn run_capability_preflight(
    module_ids: &[ModuleId],
    observations: Vec<CapabilityObservation>,
    required_capability_ids: &[&str],
) -> Result<CapabilityCatalog, String> {
    preflight_capabilities(module_ids, observations, required_capability_ids)
        .map_err(|e| format!("capability preflight: {e}"))
}

/// Ordered gate used by tests and host assembly:
/// preflight must succeed before migration / listener side effects run.
pub fn run_pre_side_effect_gate(
    module_ids: &[ModuleId],
    observations: Vec<CapabilityObservation>,
    required_capability_ids: &[&str],
    markers: &mut SideEffectMarkers,
    migrate: impl FnOnce(&mut SideEffectMarkers),
    bind_listeners: impl FnOnce(&mut SideEffectMarkers),
) -> Result<CapabilityCatalog, String> {
    assert!(
        !markers.migration && !markers.listener,
        "side effects must start unset"
    );
    let catalog = run_capability_preflight(module_ids, observations, required_capability_ids)?;
    migrate(markers);
    bind_listeners(markers);
    Ok(catalog)
}
