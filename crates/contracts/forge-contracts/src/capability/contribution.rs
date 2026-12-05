//! CapabilityContribution: Module-owned atomic CapabilityBindings.

use std::collections::BTreeSet;

use forge_kernel::core::ModuleId;

use super::binding::CapabilityBinding;
use super::error::{CapabilityError, CapabilityErrorCode, CapabilityResult};

/// One Module-owned atomic binding (ownership is the registering ModuleId).
#[derive(Clone, Debug)]
pub struct OwnedCapabilityBinding {
    pub module_id: ModuleId,
    pub binding: CapabilityBinding,
}

/// Contribution slot payload carrying atomic CapabilityBindings.
///
/// Projection-specific metadata stays outside this contribution.
#[derive(Clone, Debug, Default)]
pub struct CapabilityContribution {
    entries: Vec<OwnedCapabilityBinding>,
}

impl CapabilityContribution {
    /// Build a contribution for a single Module from already-atomic bindings.
    /// Duplicate capability ids within the Module fail closed.
    pub fn try_new(
        module_id: ModuleId,
        bindings: Vec<CapabilityBinding>,
    ) -> CapabilityResult<Self> {
        let mut seen = BTreeSet::new();
        let mut entries = Vec::with_capacity(bindings.len());
        for binding in bindings {
            let id = binding.descriptor().id.as_str();
            if !seen.insert(id.to_string()) {
                return Err(CapabilityError::new(
                    CapabilityErrorCode::Duplicate,
                    format!("duplicate capability id `{id}` in CapabilityContribution"),
                ));
            }
            entries.push(OwnedCapabilityBinding {
                module_id: module_id.clone(),
                binding,
            });
        }
        Ok(Self { entries })
    }

    /// Merge another Module's contribution (concat). Cross-module uniqueness is
    /// enforced later by the compose Capability catalog.
    pub fn merge(&mut self, other: Self) {
        self.entries.extend(other.entries);
    }

    pub fn entries(&self) -> &[OwnedCapabilityBinding] {
        &self.entries
    }

    pub fn into_entries(self) -> Vec<OwnedCapabilityBinding> {
        self.entries
    }
}
