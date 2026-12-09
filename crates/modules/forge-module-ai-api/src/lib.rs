//! Stable AI gateway contracts for Forge modules.
//!
//! Business callers depend on this crate only — never on provider adapters.

#![forbid(unsafe_code)]

mod gateway;
mod types;

/// Stable Module id for the AI gateway Module (`forge.module.ai`).
pub const MODULE_ID: &str = "forge.module.ai";

pub use gateway::{
    AiFuture, AiGateway, AiStreamFuture, BoxedRealtimeSession, MediaJobFuture, ModelStream,
    RealtimeClientEvent, RealtimeFuture, RealtimeServerEvent, RealtimeSession,
};
pub use types::*;
