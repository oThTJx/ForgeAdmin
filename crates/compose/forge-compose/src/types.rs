use serde::{Deserialize, Serialize};

/// One mountable module row in a composed profile (DSH entry analogue).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ModuleRow {
    /// Stable row id for patch replace semantics.
    pub id: String,
    /// Module identity (`forge.module.*`).
    pub module: String,
    #[serde(default = "default_true")]
    pub enable: bool,
    /// Opaque module config (reserved).
    #[serde(default = "empty_table")]
    pub config: toml::Value,
}

fn default_true() -> bool {
    true
}

fn empty_table() -> toml::Value {
    toml::Value::Table(Default::default())
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct BundleManifest {
    pub name: String,
    #[serde(default)]
    pub modules: Vec<ModuleRow>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProfileManifest {
    pub name: String,
    /// Ordered bundle names (files: `bundles/{name}.bundle.toml`).
    pub bundles: Vec<String>,
    /// Optional profile-local overrides applied after bundles.
    #[serde(default)]
    pub modules: Vec<ModuleRow>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum PatchOp {
    /// Insert or replace rows by id.
    Upsert { upsert: Vec<ModuleRow> },
}

#[derive(Debug, Clone)]
pub struct ResolvedProfile {
    pub name: String,
    pub modules: Vec<ModuleRow>,
}
