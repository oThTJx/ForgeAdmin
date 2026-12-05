//! Additive UI slot specs (Plan 2 Task 10).

use serde::{Deserialize, Serialize};

/// Host-projected UI slot: mounts a registered `component_key` into a named slot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiSlotSpec {
    /// Stable slot id, e.g. `mall.order.detail`.
    pub slot: String,
    /// Must be registered in the product `componentRegistry`.
    pub component_key: String,
    /// Lower sorts first.
    pub order: i32,
}

impl UiSlotSpec {
    pub fn new(
        slot: impl Into<String>,
        component_key: impl Into<String>,
        order: i32,
    ) -> Self {
        Self {
            slot: slot.into(),
            component_key: component_key.into(),
            order,
        }
    }
}
