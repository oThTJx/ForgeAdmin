//! Stable public platform contracts.
//!
//! Runtime crates may re-export these types but must not redefine them.
//! This crate may depend on `forge-kernel` only; it must not depend on Web,
//! Data, Auth, Admin, Jobs, Agent, or application runtimes.

pub mod admin;
pub mod agent;
pub mod analytics;
pub mod auth;
pub mod cache;
pub mod canonical;
pub mod capability;
pub mod data;
pub mod events;
pub mod jobs;
pub mod obs;
pub mod run;
pub mod settings;
pub mod storage;
pub mod version;
pub mod web;
pub mod workflow;

pub use version::{CompatibilityLevel, PlatformVersion, PLATFORM_API_VERSION};

/// Re-export kernel primitives that contracts share without pulling runtimes.
pub use forge_kernel as kernel;
