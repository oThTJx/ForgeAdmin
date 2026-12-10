//! Freeze guard for SQL constants baked into frozen host migrations.
//!
//! `PG_CATALOG_SCHEMA_SQL` is the payload of host migration 1 and
//! `MENU_PRESENTATION_SQL` of migration 19. The ledger stores each applied
//! migration's checksum and refuses to boot when it changes, so editing either
//! constant strands every existing database. New DDL must go into a fresh
//! constant plus a new host version (`RBAC_V2_SQL` / `MENU_BUTTONS_SQL` →
//! version 23).
//!
//! If one of these assertions fails, revert the constant to `git show
//! HEAD:<path>` byte-for-byte and put the change in a new migration.
#![cfg(feature = "postgres")]

use forge_module_system::{MENU_PRESENTATION_SQL, PG_CATALOG_SCHEMA_SQL};
use sha2::{Digest, Sha256};

fn sha256_hex(text: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(text.as_bytes());
    hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

#[test]
fn pg_catalog_schema_sql_is_frozen() {
    assert_eq!(
        sha256_hex(PG_CATALOG_SCHEMA_SQL),
        "7dcc72f8887f3c323ad747c72f331d0544d5cd5bc7da8177a11a5fabb65dde2c",
        "PG_CATALOG_SCHEMA_SQL is embedded in host migration 1; \
         restore it byte-for-byte from HEAD and add a new migration instead"
    );
}

#[test]
fn menu_presentation_sql_is_frozen() {
    assert_eq!(
        sha256_hex(MENU_PRESENTATION_SQL),
        "2abbb8d41a1f13763e65c93477ee628c65b9c0fa53dd624512783cd1d3b7cb4f",
        "MENU_PRESENTATION_SQL is embedded in host migration 19; \
         restore it byte-for-byte from HEAD and add a new migration instead"
    );
}
