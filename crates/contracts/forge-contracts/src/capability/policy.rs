//! Capability policy demand surface (named policy + structured demands).

use serde::{Deserialize, Serialize};

/// Named policy requirement resolved by the Profile policy registry.
///
/// Must not collapse to a single flat permission string: permissions, scopes,
/// and obligations remain explicit lists.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CapabilityPolicy {
    /// Named policy requirement resolved by the Profile policy registry.
    pub policy: String,
    pub permissions: Vec<String>,
    pub scopes: Vec<String>,
    pub obligations: Vec<String>,
}
