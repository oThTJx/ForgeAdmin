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

/// Host surface kind declared by a profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum HostKind {
    #[default]
    Admin,
    Minimal,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct BundleManifest {
    pub name: String,
    #[serde(default)]
    pub modules: Vec<ModuleRow>,
}

/// `[compile]` section: Cargo feature set this profile's SKU builds with.
///
/// The profile is the single authority for the compiled feature set; the
/// binary feature flags only trim what is linked into it.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct CompileSection {
    #[serde(default)]
    pub features: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProfileManifest {
    pub name: String,
    /// Host surface (defaults to `admin`).
    #[serde(default)]
    pub kind: HostKind,
    /// Ordered bundle names (files: `bundles/{name}.bundle.toml`).
    pub bundles: Vec<String>,
    /// Optional profile-local overrides applied after bundles.
    #[serde(default)]
    pub modules: Vec<ModuleRow>,
    /// Optional `[ai]` model policy (Plan 3A). Parsed/validated by `forge-model`.
    #[serde(default)]
    pub ai: Option<toml::Value>,
    /// Optional `[assistant]` profiles (Plan 3B). Parsed by `forge-assistant`.
    #[serde(default)]
    pub assistant: Option<toml::Value>,
    /// Optional `[compile]` SKU feature set. Consumed by host fail-closed validation.
    #[serde(default)]
    pub compile: Option<CompileSection>,
}

impl ProfileManifest {
    /// Construct a profile without an `[ai]` section (common in unit tests).
    pub fn new(name: impl Into<String>, bundles: Vec<String>) -> Self {
        Self {
            name: name.into(),
            kind: HostKind::default(),
            bundles,
            modules: Vec::new(),
            ai: None,
            assistant: None,
            compile: None,
        }
    }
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
    pub kind: HostKind,
    pub modules: Vec<ModuleRow>,
    /// Retained `[ai]` section from the source profile (if any).
    pub ai: Option<toml::Value>,
    /// Retained `[assistant]` section from the source profile (if any).
    pub assistant: Option<toml::Value>,
    /// Cargo feature set declared by the source profile `[compile]` (if any).
    pub compile_features: Vec<String>,
    /// True when the source profile carried a `[compile]` section (even empty).
    /// Distinguishes an explicit SKU declaration from legacy profiles.
    pub compile_declared: bool,
}
