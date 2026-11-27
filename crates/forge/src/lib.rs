//! Forge umbrella crate — re-exports only (ADR-004 / ADR-014 / ADR-018).
//!
//! ```toml
//! forge = { path = "...", default-features = false, features = ["web", "data", "auth-web"] }
//! # jobs + Postgres queue: features = ["jobs-postgres"]
//! ```

#![cfg_attr(not(feature = "kernel"), allow(unused_imports))]

#[cfg(feature = "kernel")]
pub mod core {
    pub use forge_core::*;
}

#[cfg(feature = "kernel")]
pub mod di {
    pub use forge_di::*;
}

#[cfg(feature = "kernel")]
pub mod lifecycle {
    pub use forge_lifecycle::*;
}

#[cfg(feature = "kernel")]
pub mod module {
    pub use forge_module::*;
}

#[cfg(feature = "kernel")]
pub mod config {
    pub use forge_config::*;
}

#[cfg(feature = "kernel")]
pub mod context {
    pub use forge_context::*;
}

#[cfg(feature = "web")]
pub mod web {
    pub use forge_web::*;
}

#[cfg(feature = "web")]
pub mod web_axum {
    pub use forge_web_axum::*;
}

#[cfg(feature = "data")]
pub mod data {
    pub use forge_data::*;
}

#[cfg(feature = "postgres")]
pub mod data_postgres {
    pub use forge_data_postgres::*;
}

#[cfg(feature = "auth")]
pub mod auth {
    pub use forge_auth::*;
}

#[cfg(feature = "admin")]
pub mod admin {
    pub use forge_admin::*;
}

#[cfg(feature = "agent")]
pub mod agent {
    pub use forge_agent::*;
}

#[cfg(feature = "jobs")]
pub mod jobs {
    pub use forge_jobs::*;
}

#[cfg(feature = "obs")]
pub mod obs {
    pub use forge_obs::*;
}
