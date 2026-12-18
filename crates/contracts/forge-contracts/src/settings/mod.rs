//! Settings contribution metadata (ADR-031 §6).
//!
//! Modules declare the runtime switches they own through a fixed
//! [`SettingsKeyContribution`] slot on `ModuleContributions`. The settings
//! module owns storage, resolution, the Admin surface and the revision counter;
//! no module may create a private config table or write `forge_settings`
//! directly.
//!
//! Key naming is `{owner}.{area}.{name}` (three lowercase segments). A key is
//! registered with its value type, scope (`deployment | tenant`), default,
//! display group and i18n title.

use serde::{Deserialize, Serialize};
use serde_json::Value as JsonValue;
use std::collections::BTreeMap;

/// Storage/validation type of a registered settings value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SettingsValueType {
    Bool,
    Int,
    String,
}

impl SettingsValueType {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Bool => "bool",
            Self::Int => "int",
            Self::String => "string",
        }
    }

    /// True when `value` is a JSON representation of this type.
    pub fn accepts(self, value: &JsonValue) -> bool {
        match self {
            Self::Bool => value.is_boolean(),
            Self::Int => value.as_i64().is_some() || value.as_u64().is_some(),
            Self::String => value.is_string(),
        }
    }
}

/// Settings row scope (three-layer model 2026-12-18):
/// - `Deployment` (Platform): `tenant_id NULL`, `tenant_product_id NULL`
/// - `Tenant`: real tenant, no product
/// - `TenantProduct`: real tenant + stable `tenant_product_id`
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SettingsScope {
    Deployment,
    Tenant,
    TenantProduct,
}

impl SettingsScope {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Deployment => "deployment",
            Self::Tenant => "tenant",
            Self::TenantProduct => "tenant_product",
        }
    }

    /// Permission code that authorizes a write of this scope.
    pub const fn write_permission(self) -> &'static str {
        match self {
            Self::Deployment => "settings.deployment.write",
            Self::Tenant => "settings.tenant.write",
            Self::TenantProduct => "settings.product.write",
        }
    }
}

/// Writer authority resolved by the HTTP layer from the session principal.
///
/// The service rejects a write whose authority does not match the registered
/// key scope; the permission check itself happens in the route.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsWriteAuthority {
    Deployment,
    Tenant,
    TenantProduct,
}

impl SettingsWriteAuthority {
    pub const fn scope(self) -> SettingsScope {
        match self {
            Self::Deployment => SettingsScope::Deployment,
            Self::Tenant => SettingsScope::Tenant,
            Self::TenantProduct => SettingsScope::TenantProduct,
        }
    }
}

/// One Module-declared typed settings key.
#[derive(Debug, Clone, PartialEq)]
pub struct SettingsKey {
    /// `{owner}.{area}.{name}` (three lowercase dot-separated segments).
    pub key: String,
    pub value_type: SettingsValueType,
    pub scope: SettingsScope,
    pub default: JsonValue,
    /// Admin UI grouping (e.g. `ui`).
    pub group: String,
    /// Display title keyed by locale (`zh-CN`, `en-US`).
    pub title_i18n: BTreeMap<String, String>,
    pub description: Option<String>,
}

impl SettingsKey {
    pub fn new(
        key: impl Into<String>,
        value_type: SettingsValueType,
        scope: SettingsScope,
        default: JsonValue,
    ) -> Self {
        Self {
            key: key.into(),
            value_type,
            scope,
            default,
            group: "general".into(),
            title_i18n: BTreeMap::new(),
            description: None,
        }
    }

    pub fn bool(key: impl Into<String>, scope: SettingsScope, default: bool) -> Self {
        Self::new(
            key,
            SettingsValueType::Bool,
            scope,
            JsonValue::Bool(default),
        )
    }

    pub fn int(key: impl Into<String>, scope: SettingsScope, default: i64) -> Self {
        Self::new(key, SettingsValueType::Int, scope, JsonValue::from(default))
    }

    pub fn string(key: impl Into<String>, scope: SettingsScope, default: &str) -> Self {
        Self::new(
            key,
            SettingsValueType::String,
            scope,
            JsonValue::String(default.to_string()),
        )
    }

    pub fn group(mut self, group: impl Into<String>) -> Self {
        self.group = group.into();
        self
    }

    pub fn title_i18n(mut self, zh: impl Into<String>, en: impl Into<String>) -> Self {
        self.title_i18n.insert("zh-CN".into(), zh.into());
        self.title_i18n.insert("en-US".into(), en.into());
        self
    }

    pub fn description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// Permission that authorizes writing this key's scope.
    pub const fn write_permission(&self) -> &'static str {
        self.scope.write_permission()
    }

    /// Validate key shape, default type and display metadata.
    pub fn validate(&self) -> Result<(), String> {
        validate_settings_key_name(&self.key)?;
        if !self.value_type.accepts(&self.default) {
            return Err(format!(
                "settings key `{}` default is not a {}",
                self.key,
                self.value_type.as_str()
            ));
        }
        if self.group.trim().is_empty() {
            return Err(format!(
                "settings key `{}` group must not be empty",
                self.key
            ));
        }
        Ok(())
    }
}

/// Validate the `{owner}.{area}.{name}` key shape.
pub fn validate_settings_key_name(key: &str) -> Result<(), String> {
    let parts: Vec<&str> = key.split('.').collect();
    if parts.len() != 3 {
        return Err(format!(
            "settings key `{key}` must be `{{owner}}.{{area}}.{{name}}`"
        ));
    }
    for part in parts {
        let mut chars = part.chars();
        let Some(first) = chars.next() else {
            return Err(format!("settings key `{key}` has an empty segment"));
        };
        if !(first.is_ascii_lowercase() || first.is_ascii_digit()) {
            return Err(format!(
                "settings key `{key}` segment `{part}` must start lowercase"
            ));
        }
        if !part
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
        {
            return Err(format!(
                "settings key `{key}` segment `{part}` must be lowercase letters, digits, `-` or `_`"
            ));
        }
    }
    Ok(())
}

/// Fixed contribution family: typed settings keys declared by Modules.
#[derive(Debug, Default, Clone)]
pub struct SettingsKeyContribution {
    pub keys: Vec<SettingsKey>,
}

impl SettingsKeyContribution {
    pub fn from_keys(keys: Vec<SettingsKey>) -> Self {
        Self { keys }
    }

    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }

    /// Append another Module's keys. Duplicate rejection happens in
    /// `ModuleContributions::merge` (fixed aggregate).
    pub fn merge(&mut self, other: Self) {
        self.keys.extend(other.keys);
    }

    /// Validate every declared key.
    pub fn validate(&self) -> Result<(), String> {
        for key in &self.keys {
            key.validate()?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_shape_is_owner_area_name() {
        assert!(validate_settings_key_name("ui.multi_app.enabled").is_ok());
        assert!(validate_settings_key_name("ui.multi_app").is_err());
        assert!(validate_settings_key_name("UI.multi_app.enabled").is_err());
        assert!(validate_settings_key_name("ui..enabled").is_err());
        assert!(validate_settings_key_name("ui.multi_app.enabled.more").is_err());
    }

    #[test]
    fn default_must_match_declared_type() {
        let key = SettingsKey::bool("ui.multi_app.enabled", SettingsScope::Deployment, false);
        assert!(key.validate().is_ok());
        assert_eq!(key.write_permission(), "settings.deployment.write");

        let broken = SettingsKey::new(
            "ui.multi_app.enabled",
            SettingsValueType::Bool,
            SettingsScope::Deployment,
            JsonValue::from(1),
        );
        assert!(broken.validate().is_err());
    }

    #[test]
    fn value_types_accept_only_their_json_shape() {
        assert!(SettingsValueType::Bool.accepts(&JsonValue::Bool(true)));
        assert!(!SettingsValueType::Bool.accepts(&JsonValue::from(1)));
        assert!(SettingsValueType::Int.accepts(&JsonValue::from(7)));
        assert!(!SettingsValueType::Int.accepts(&JsonValue::from("7")));
        assert!(SettingsValueType::String.accepts(&JsonValue::from("x")));
    }
}
