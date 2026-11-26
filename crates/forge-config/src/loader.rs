use crate::error::{ConfigError, ConfigResult};
use crate::validate::Validate;
use serde::de::DeserializeOwned;
use std::path::Path;

pub fn load_from_str<T>(toml_text: &str) -> ConfigResult<T>
where
    T: DeserializeOwned + Validate,
{
    let value: T = toml::from_str(toml_text).map_err(|e| ConfigError::Parse(e.to_string()))?;
    value.validate()?;
    Ok(value)
}

pub fn load_toml_file<T>(path: impl AsRef<Path>) -> ConfigResult<T>
where
    T: DeserializeOwned + Validate,
{
    let text = std::fs::read_to_string(path.as_ref())
        .map_err(|e| ConfigError::Io(e.to_string()))?;
    load_from_str(&text)
}

/// Overlay `FORGE_` env vars onto a TOML document string then parse.
///
/// Mapping: `FORGE_APP__NAME=foo` → `[app] name = "foo"` style flat keys via
/// `section__key` → nested table. Values are strings unless parseable as bool/int.
pub fn overlay_env(base_toml: &str, prefix: &str) -> ConfigResult<String> {
    let mut root: toml::Value =
        toml::from_str(base_toml).map_err(|e| ConfigError::Parse(e.to_string()))?;

    let prefix = prefix.to_ascii_uppercase();
    for (key, value) in std::env::vars() {
        let upper = key.to_ascii_uppercase();
        if !upper.starts_with(&prefix) {
            continue;
        }
        let rest = &upper[prefix.len()..];
        if rest.is_empty() {
            continue;
        }
        let parts: Vec<&str> = rest.split("__").filter(|p| !p.is_empty()).collect();
        if parts.is_empty() {
            continue;
        }
        set_path(&mut root, &parts, parse_env_value(&value));
    }

    toml::to_string_pretty(&root).map_err(|e| ConfigError::Parse(e.to_string()))
}

fn parse_env_value(raw: &str) -> toml::Value {
    if let Ok(b) = raw.parse::<bool>() {
        return toml::Value::Boolean(b);
    }
    if let Ok(i) = raw.parse::<i64>() {
        return toml::Value::Integer(i);
    }
    toml::Value::String(raw.to_string())
}

fn set_path(root: &mut toml::Value, parts: &[&str], value: toml::Value) {
    use toml::Value;
    if parts.len() == 1 {
        if let Value::Table(table) = root {
            table.insert(parts[0].to_ascii_lowercase(), value);
        }
        return;
    }
    if let Value::Table(table) = root {
        let key = parts[0].to_ascii_lowercase();
        let entry = table
            .entry(key)
            .or_insert_with(|| Value::Table(toml::map::Map::new()));
        set_path(entry, &parts[1..], value);
    }
}

/// Load base TOML, apply env overlay, validate.
pub fn load_with_env<T>(base_toml: &str, env_prefix: &str) -> ConfigResult<T>
where
    T: DeserializeOwned + Validate,
{
    let merged = overlay_env(base_toml, env_prefix)?;
    load_from_str(&merged)
}
