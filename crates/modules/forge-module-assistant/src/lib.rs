//! First-class AI assistant Module (`forge.module.assistant`).

#![forbid(unsafe_code)]

mod catalog;
mod config;
mod runtime;

pub use catalog::catalog_descriptor;
pub use runtime::{
    AssistantRuntimeSlot, AssistantRuntimeState, AssistantStartupError, CustomerRuntimeState,
    OperatorRuntimeState,
};

/// Stable Module id.
pub const MODULE_ID: &str = "forge.module.assistant";
