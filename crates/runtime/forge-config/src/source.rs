//! Configuration source layers and merge helpers.

use crate::{ConfigError, ConfigSnapshot};
use serde_json::{Map, Number, Value};
use std::collections::BTreeMap;

/// Named origin of a configuration overlay.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfigSourceKind {
    Defaults,
    Toml,
    Env,
    SecretProvider,
    Cli,
}

impl ConfigSourceKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Defaults => "defaults",
            Self::Toml => "toml",
            Self::Env => "env",
            Self::SecretProvider => "secret_provider",
            Self::Cli => "cli",
        }
    }
}

/// A single overlay that can be merged into a [`ConfigSnapshot`].
pub trait ConfigSource {
    fn name(&self) -> &str;
    fn kind(&self) -> ConfigSourceKind;
    fn apply(&self, snap: &mut ConfigSnapshot) -> Result<(), ConfigError>;
}

/// JSON object used as the built-in defaults layer.
#[derive(Debug, Clone)]
pub struct DefaultsSource {
    value: Value,
}

impl DefaultsSource {
    pub fn new(value: Value) -> Result<Self, ConfigError> {
        ensure_object(&value)?;
        Ok(Self { value })
    }
}

impl ConfigSource for DefaultsSource {
    fn name(&self) -> &str {
        "defaults"
    }

    fn kind(&self) -> ConfigSourceKind {
        ConfigSourceKind::Defaults
    }

    fn apply(&self, snap: &mut ConfigSnapshot) -> Result<(), ConfigError> {
        deep_merge(snap.values_mut(), &self.value);
        snap.push_source(self.name());
        Ok(())
    }
}

/// TOML document overlay.
#[derive(Debug, Clone)]
pub struct TomlSource {
    name: String,
    document: String,
}

impl TomlSource {
    pub fn from_str(document: impl Into<String>) -> Self {
        Self {
            name: "toml".into(),
            document: document.into(),
        }
    }

    pub fn named(name: impl Into<String>, document: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            document: document.into(),
        }
    }
}

impl ConfigSource for TomlSource {
    fn name(&self) -> &str {
        &self.name
    }

    fn kind(&self) -> ConfigSourceKind {
        ConfigSourceKind::Toml
    }

    fn apply(&self, snap: &mut ConfigSnapshot) -> Result<(), ConfigError> {
        let toml_value: toml::Value = toml::from_str(&self.document)
            .map_err(|e| ConfigError::Parse(format!("toml: {e}")))?;
        let json = toml_to_json(toml_value)?;
        ensure_object(&json)?;
        deep_merge(snap.values_mut(), &json);
        snap.push_source(self.name());
        Ok(())
    }
}

/// Environment-style overlays (`FORGE_SECTION__KEY=value`).
#[derive(Debug, Clone)]
pub struct EnvSource {
    name: String,
    prefix: String,
    pairs: Vec<(String, String)>,
}

impl EnvSource {
    pub fn from_pairs(pairs: impl IntoIterator<Item = (impl Into<String>, impl Into<String>)>) -> Self {
        Self {
            name: "env".into(),
            prefix: "FORGE_".into(),
            pairs: pairs
                .into_iter()
                .map(|(k, v)| (k.into(), v.into()))
                .collect(),
        }
    }

    pub fn from_process(prefix: impl Into<String>) -> Self {
        let prefix = prefix.into();
        let pairs = std::env::vars().collect::<Vec<_>>();
        Self {
            name: "env".into(),
            prefix,
            pairs,
        }
    }
}

impl ConfigSource for EnvSource {
    fn name(&self) -> &str {
        &self.name
    }

    fn kind(&self) -> ConfigSourceKind {
        ConfigSourceKind::Env
    }

    fn apply(&self, snap: &mut ConfigSnapshot) -> Result<(), ConfigError> {
        let prefix = self.prefix.to_ascii_uppercase();
        let mut overlay = Value::Object(Map::new());
        for (key, value) in &self.pairs {
            let upper = key.to_ascii_uppercase();
            if !upper.starts_with(&prefix) {
                continue;
            }
            let rest = &upper[prefix.len()..];
            if rest.is_empty() {
                continue;
            }
            let parts: Vec<String> = rest
                .split("__")
                .filter(|p| !p.is_empty())
                .map(|p| p.to_ascii_lowercase())
                .collect();
            if parts.is_empty() {
                continue;
            }
            set_path(
                &mut overlay,
                &parts.iter().map(String::as_str).collect::<Vec<_>>(),
                parse_scalar(value),
            )?;
        }
        if overlay.as_object().map(|o| !o.is_empty()).unwrap_or(false) {
            deep_merge(snap.values_mut(), &overlay);
            snap.push_source(self.name());
        }
        Ok(())
    }
}

/// Generic dotted-key map overlay (used by tests / adapters).
#[derive(Debug, Clone)]
pub struct MapSource {
    name: String,
    kind: ConfigSourceKind,
    pairs: BTreeMap<String, Value>,
}

impl MapSource {
    pub fn env_like(pairs: impl IntoIterator<Item = (impl Into<String>, impl Into<String>)>) -> EnvSource {
        EnvSource::from_pairs(pairs)
    }

    pub fn new(
        name: impl Into<String>,
        kind: ConfigSourceKind,
        pairs: impl IntoIterator<Item = (impl Into<String>, Value)>,
    ) -> Self {
        Self {
            name: name.into(),
            kind,
            pairs: pairs
                .into_iter()
                .map(|(k, v)| (k.into(), v))
                .collect(),
        }
    }
}

impl ConfigSource for MapSource {
    fn name(&self) -> &str {
        &self.name
    }

    fn kind(&self) -> ConfigSourceKind {
        self.kind
    }

    fn apply(&self, snap: &mut ConfigSnapshot) -> Result<(), ConfigError> {
        for (path, value) in &self.pairs {
            snap.set_path(path, value.clone())?;
        }
        snap.push_source(self.name());
        Ok(())
    }
}

/// Development CLI overrides (`app.name=cli`).
#[derive(Debug, Clone)]
pub struct CliOverrides {
    pairs: BTreeMap<String, Value>,
}

impl CliOverrides {
    pub fn from_pairs(pairs: impl IntoIterator<Item = (impl Into<String>, Value)>) -> Self {
        Self {
            pairs: pairs
                .into_iter()
                .map(|(k, v)| (k.into(), v))
                .collect(),
        }
    }
}

impl ConfigSource for CliOverrides {
    fn name(&self) -> &str {
        "cli"
    }

    fn kind(&self) -> ConfigSourceKind {
        ConfigSourceKind::Cli
    }

    fn apply(&self, snap: &mut ConfigSnapshot) -> Result<(), ConfigError> {
        for (path, value) in &self.pairs {
            snap.set_path(path, value.clone())?;
        }
        if !self.pairs.is_empty() {
            snap.push_source(self.name());
        }
        Ok(())
    }
}

pub(crate) fn ensure_object(value: &Value) -> Result<(), ConfigError> {
    if value.is_object() {
        Ok(())
    } else {
        Err(ConfigError::Parse(
            "configuration root must be a JSON object".into(),
        ))
    }
}

pub(crate) fn deep_merge(dst: &mut Value, src: &Value) {
    match (dst, src) {
        (Value::Object(dst_map), Value::Object(src_map)) => {
            for (k, v) in src_map {
                match dst_map.get_mut(k) {
                    Some(existing) => deep_merge(existing, v),
                    None => {
                        dst_map.insert(k.clone(), v.clone());
                    }
                }
            }
        }
        (dst, src) => *dst = src.clone(),
    }
}

pub(crate) fn set_path(root: &mut Value, parts: &[&str], value: Value) -> Result<(), ConfigError> {
    if parts.is_empty() {
        return Err(ConfigError::Parse("empty config path".into()));
    }
    if parts.len() == 1 {
        let obj = root.as_object_mut().ok_or_else(|| {
            ConfigError::Parse("cannot set path on non-object config root".into())
        })?;
        obj.insert(parts[0].to_string(), value);
        return Ok(());
    }
    let obj = root
        .as_object_mut()
        .ok_or_else(|| ConfigError::Parse("cannot set path on non-object".into()))?;
    let entry = obj
        .entry(parts[0].to_string())
        .or_insert_with(|| Value::Object(Map::new()));
    if !entry.is_object() {
        *entry = Value::Object(Map::new());
    }
    set_path(entry, &parts[1..], value)
}

fn parse_scalar(raw: &str) -> Value {
    if let Ok(b) = raw.parse::<bool>() {
        return Value::Bool(b);
    }
    if let Ok(i) = raw.parse::<i64>() {
        return Value::Number(Number::from(i));
    }
    if let Ok(f) = raw.parse::<f64>() {
        if let Some(n) = Number::from_f64(f) {
            return Value::Number(n);
        }
    }
    Value::String(raw.to_string())
}

fn toml_to_json(value: toml::Value) -> Result<Value, ConfigError> {
    serde_json::to_value(value).map_err(|e| ConfigError::Parse(format!("toml->json: {e}")))
}
