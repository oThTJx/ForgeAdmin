#![allow(dead_code)] // Shared by multiple integration-test binaries.

//! Shared helpers for host integration tests.
//!
//! These helpers must not mutate process environment variables so parallel
//! cargo test workers stay isolated.

use forge_admin_server::config::AppConfig;

/// Read `FORGE_DATABASE_URL` without writing env state.
pub fn database_url_from_env() -> Option<String> {
    std::env::var("FORGE_DATABASE_URL")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

/// Deterministic host config for harness tests.
pub fn test_config(database_url: impl Into<String>) -> AppConfig {
    AppConfig::for_test(database_url)
}

/// Embedded Admin profile for host construction tests.
pub fn admin_profile() -> forge_compose::ResolvedProfile {
    forge_admin_server::profile::load_boot_profile(None, None)
        .expect("embedded admin profile must resolve")
}
