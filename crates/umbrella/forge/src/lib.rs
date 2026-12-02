//! Forge umbrella crate ? re-exports only.
//!
//! ```toml
//! forge = { path = "...", default-features = false, features = ["web", "data", "auth-web"] }
//! # jobs + Postgres queue: features = ["jobs-postgres"]
//! ```

#![cfg_attr(not(feature = "kernel"), allow(unused_imports))]

#[cfg(feature = "kernel")]
pub mod core {
    pub use forge_kernel::core::*;
}

#[cfg(feature = "kernel")]
pub mod di {
    pub use forge_kernel::di::*;
}

#[cfg(feature = "kernel")]
pub mod lifecycle {
    pub use forge_kernel::lifecycle::*;
}

#[cfg(feature = "kernel")]
pub mod module {
    pub use forge_kernel::module::*;
}

#[cfg(feature = "kernel")]
pub mod config {
    pub use forge_kernel::config::*;
}

#[cfg(feature = "kernel")]
pub mod context {
    pub use forge_kernel::context::*;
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
    pub use forge_admin_runtime::*;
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

#[cfg(feature = "cache")]
pub mod cache {
    pub use forge_cache::*;
}

#[cfg(feature = "cache-redis")]
pub mod cache_redis {
    pub use forge_cache_redis::*;
}

#[cfg(feature = "seed")]
pub mod seed {
    pub use forge_seed::*;
}
