//! CapabilityContribution: Module-owned atomic CapabilityBindings.

use std::collections::BTreeSet;

use super::binding::CapabilityBinding;
use super::error::{CapabilityError, CapabilityErrorCode, CapabilityResult};

/// Contribution slot payload carrying atomic CapabilityBindings.
///
/// Projection-specific metadata stays outside this contribution.
#[derive(Clone, Debug)]
pub struct CapabilityContribution {
    bindings: Vec<CapabilityBinding>,
}

impl CapabilityContribution {
    /// Build a contribution from already-atomic bindings.
    /// Duplicate capability ids fail closed.
    pub fn try_new(bindings: Vec<CapabilityBinding>) -> CapabilityResult<Self> {
        let mut seen = BTreeSet::new();
        for binding in &bindings {
            let id = binding.descriptor().id.as_str();
            if !seen.insert(id.to_string()) {
                return Err(CapabilityError::new(
                    CapabilityErrorCode::Duplicate,
                    format!("duplicate capability id `{id}` in CapabilityContribution"),
                ));
            }
        }
        Ok(Self { bindings })
    }

    pub fn bindings(&self) -> &[CapabilityBinding] {
        &self.bindings
    }

    pub fn into_bindings(self) -> Vec<CapabilityBinding> {
        self.bindings
    }
}
