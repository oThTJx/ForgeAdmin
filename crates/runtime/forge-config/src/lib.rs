//! Typed configuration loading with secret safety and JSON Schema checks.
//!
//! Merge order (later wins): defaults → TOML → env → secret provider → CLI.

mod secret;
mod source;

pub use secret::{NullSecretProvider, SecretProvider, SecretString};
pub use source::{
    CliOverrides, ConfigSource, ConfigSourceKind, DefaultsSource, EnvSource, MapSource, TomlSource,
};

use serde_json::{json, Map, Value};
use source::{ensure_object, set_path};
use std::collections::{BTreeMap, BTreeSet};
use thiserror::Error;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum ConfigError {
    #[error("config parse error: {0}")]
    Parse(String),
    #[error("config validation failed: {0}")]
    Validation(String),
    #[error("unknown critical configuration field `{field}`")]
    UnknownCritical { field: String },
    #[error("config io error: {0}")]
    Io(String),
    #[error("secret provider error: {0}")]
    Secret(String),
}

impl From<forge_kernel::config::ConfigError> for ConfigError {
    fn from(value: forge_kernel::config::ConfigError) -> Self {
        match value {
            forge_kernel::config::ConfigError::Parse(m) => Self::Parse(m),
            forge_kernel::config::ConfigError::Validation(m) => Self::Validation(m),
            forge_kernel::config::ConfigError::Io(m) => Self::Io(m),
            forge_kernel::config::ConfigError::UnknownCritical { field } => {
                Self::UnknownCritical { field }
            }
        }
    }
}

/// Immutable merged configuration view.
#[derive(Debug, Clone)]
pub struct ConfigSnapshot {
    values: Value,
    secrets: BTreeMap<String, SecretString>,
    restart_required: BTreeSet<String>,
    source_trace: Vec<String>,
}

impl ConfigSnapshot {
    pub fn empty() -> Self {
        Self {
            values: Value::Object(Map::new()),
            secrets: BTreeMap::new(),
            restart_required: BTreeSet::new(),
            source_trace: Vec::new(),
        }
    }

    pub fn values(&self) -> &Value {
        &self.values
    }

    pub(crate) fn values_mut(&mut self) -> &mut Value {
        &mut self.values
    }

    pub fn source_trace(&self) -> &[String] {
        &self.source_trace
    }

    pub(crate) fn push_source(&mut self, name: impl Into<String>) {
        self.source_trace.push(name.into());
    }

    pub fn get(&self, path: &str) -> Option<&Value> {
        get_path(&self.values, path)
    }

    pub fn secret(&self, path: &str) -> Option<&SecretString> {
        self.secrets.get(path)
    }

    pub fn requires_restart(&self, path: &str) -> bool {
        self.restart_required.contains(path)
    }

    pub fn restart_required_paths(&self) -> &BTreeSet<String> {
        &self.restart_required
    }

    pub fn set_path(&mut self, path: &str, value: Value) -> Result<(), ConfigError> {
        let parts: Vec<&str> = path.split('.').filter(|p| !p.is_empty()).collect();
        set_path(&mut self.values, &parts, value)
    }

    pub fn redacted_json(&self) -> Value {
        let mut out = self.values.clone();
        for path in self.secrets.keys() {
            let parts: Vec<&str> = path.split('.').filter(|p| !p.is_empty()).collect();
            let _ = set_path(&mut out, &parts, Value::String("[REDACTED]".into()));
        }
        out
    }

    /// Validate the full snapshot against a JSON Schema subset.
    pub fn validate_against(&self, schema: &Value) -> Result<(), ConfigError> {
        validate_schema(&self.values, schema, "")
    }

    /// Validate `extensions.{id}` (or legacy `plugins.{id}`) against a manifest schema.
    pub fn validate_extension(
        &self,
        extension_id: &str,
        schema: &Value,
    ) -> Result<(), ConfigError> {
        let modern = format!("extensions.{extension_id}");
        let legacy = format!("plugins.{extension_id}");
        let (path, value) = if let Some(value) = self.get(&modern) {
            (modern, value)
        } else if let Some(value) = self.get(&legacy) {
            (legacy, value)
        } else {
            return Err(ConfigError::Validation(format!(
                "missing extension config at `{modern}` (or legacy `{legacy}`)"
            )));
        };
        validate_schema(value, schema, &path)
    }

    /// Paths marked restart-required whose values differ between snapshots.
    pub fn restart_required_diff(&self, other: &Self) -> Vec<String> {
        let mut keys = self.restart_required.clone();
        keys.extend(other.restart_required.iter().cloned());
        let mut out = Vec::new();
        for key in keys {
            if self.get(&key) != other.get(&key) {
                out.push(key);
            }
        }
        out
    }
}

/// Fluent loader: defaults → sources → secrets → CLI.
pub struct ConfigBuilder {
    defaults: Option<Value>,
    sources: Vec<Box<dyn ConfigSource>>,
    secret_paths: BTreeSet<String>,
    restart_required: BTreeSet<String>,
    secret_provider: Option<Box<dyn SecretProvider>>,
}

impl ConfigBuilder {
    pub fn new() -> Self {
        Self {
            defaults: None,
            sources: Vec::new(),
            secret_paths: BTreeSet::new(),
            restart_required: BTreeSet::new(),
            secret_provider: None,
        }
    }

    pub fn defaults(mut self, value: Value) -> Self {
        self.defaults = Some(value);
        self
    }

    pub fn source(mut self, source: impl ConfigSource + 'static) -> Self {
        self.sources.push(Box::new(source));
        self
    }

    pub fn secret_path(mut self, path: impl Into<String>) -> Self {
        self.secret_paths.insert(path.into());
        self
    }

    pub fn restart_required(mut self, path: impl Into<String>) -> Self {
        self.restart_required.insert(path.into());
        self
    }

    pub fn secret_provider(mut self, provider: impl SecretProvider + 'static) -> Self {
        self.secret_provider = Some(Box::new(provider));
        self
    }

    pub fn load(self) -> Result<ConfigSnapshot, ConfigError> {
        let mut snap = ConfigSnapshot::empty();
        snap.restart_required = self.restart_required;

        if let Some(defaults) = self.defaults {
            DefaultsSource::new(defaults)?.apply(&mut snap)?;
        }

        // Merge order: defaults → TOML/env/other → secret provider → CLI.
        let (cli_sources, earlier): (Vec<_>, Vec<_>) = self
            .sources
            .into_iter()
            .partition(|source| source.kind() == ConfigSourceKind::Cli);

        for source in earlier {
            source.apply(&mut snap)?;
        }

        if let Some(provider) = &self.secret_provider {
            let mut applied = false;
            for path in &self.secret_paths {
                match provider.get(path).map_err(|e| match e {
                    ConfigError::Secret(m) => ConfigError::Secret(m),
                    other => ConfigError::Secret(other.to_string()),
                })? {
                    Some(secret) => {
                        snap.secrets.insert(path.clone(), secret.clone());
                        snap.set_path(path, Value::String(secret.reveal().to_string()))?;
                        applied = true;
                    }
                    None => {}
                }
            }
            if applied {
                snap.push_source(ConfigSourceKind::SecretProvider.as_str());
            }
        } else {
            // Still mark declared secret paths if plaintext was provided earlier.
            for path in &self.secret_paths {
                if let Some(Value::String(raw)) = snap.get(path).cloned() {
                    snap.secrets
                        .insert(path.clone(), SecretString::new(raw.clone()));
                }
            }
        }

        for source in cli_sources {
            source.apply(&mut snap)?;
        }

        ensure_object(snap.values())?;
        Ok(snap)
    }
}

impl Default for ConfigBuilder {
    fn default() -> Self {
        Self::new()
    }
}

fn get_path<'a>(root: &'a Value, path: &str) -> Option<&'a Value> {
    let mut cur = root;
    for part in path.split('.').filter(|p| !p.is_empty()) {
        cur = cur.as_object()?.get(part)?;
    }
    Some(cur)
}

fn validate_schema(value: &Value, schema: &Value, path: &str) -> Result<(), ConfigError> {
    let schema_obj = schema
        .as_object()
        .ok_or_else(|| ConfigError::Validation("schema root must be an object".into()))?;

    if let Some(expected) = schema_obj.get("type").and_then(Value::as_str) {
        let ok = match expected {
            "object" => value.is_object(),
            "string" => value.is_string(),
            "integer" => value.as_i64().is_some(),
            "number" => value.as_f64().is_some(),
            "boolean" => value.is_boolean(),
            "array" => value.is_array(),
            "null" => value.is_null(),
            other => {
                return Err(ConfigError::Validation(format!(
                    "unsupported schema type `{other}`"
                )))
            }
        };
        if !ok {
            return Err(ConfigError::Validation(format!(
                "`{path}` expected type {expected}"
            )));
        }
    }

    if let Some(required) = schema_obj.get("required").and_then(Value::as_array) {
        let obj = value.as_object().ok_or_else(|| {
            ConfigError::Validation(format!("`{path}` must be an object for required checks"))
        })?;
        for key in required {
            let key = key.as_str().ok_or_else(|| {
                ConfigError::Validation("required entries must be strings".into())
            })?;
            if !obj.contains_key(key) {
                let field = join_path(path, key);
                return Err(ConfigError::Validation(format!(
                    "missing required field `{field}`"
                )));
            }
        }
    }

    if let Some(props) = schema_obj.get("properties").and_then(Value::as_object) {
        let obj = value.as_object().ok_or_else(|| {
            ConfigError::Validation(format!("`{path}` must be an object for properties"))
        })?;
        for (key, child_schema) in props {
            if let Some(child) = obj.get(key) {
                validate_schema(child, child_schema, &join_path(path, key))?;
            }
        }
    }

    let additional = schema_obj
        .get("additionalProperties")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    if !additional {
        let obj = value
            .as_object()
            .ok_or_else(|| ConfigError::Validation(format!("`{path}` must be an object")))?;
        let allowed = schema_obj
            .get("properties")
            .and_then(Value::as_object)
            .map(|m| m.keys().cloned().collect::<BTreeSet<_>>())
            .unwrap_or_default();
        for key in obj.keys() {
            if !allowed.contains(key) {
                return Err(ConfigError::UnknownCritical {
                    field: join_path(path, key),
                });
            }
        }
    }

    Ok(())
}

fn join_path(base: &str, key: &str) -> String {
    if base.is_empty() {
        key.to_string()
    } else {
        format!("{base}.{key}")
    }
}

/// Helper so docs/examples can show a minimal schema.
pub fn example_http_schema() -> Value {
    json!({
        "type": "object",
        "additionalProperties": false,
        "properties": {
            "http": {
                "type": "object",
                "additionalProperties": false,
                "properties": {
                    "host": { "type": "string" },
                    "port": { "type": "integer" }
                },
                "required": ["host", "port"]
            }
        },
        "required": ["http"]
    })
}
