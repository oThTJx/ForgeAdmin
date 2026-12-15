//! Shell composition packs — menu/API slices apps may include (ADR-030).

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Required / optional pack ids on an [`crate::ApplicationSurface`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ShellIncludes {
    pub required: &'static [&'static str],
    pub optional: &'static [&'static str],
}

/// Explicitly embeddable menu subset + Admin API prefixes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShellPack {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub title_i18n: BTreeMap<String, String>,
    pub provider_id: String,
    pub menu_ids: Vec<String>,
    pub route_prefixes: Vec<String>,
    #[serde(default)]
    pub sort: i32,
}

impl ShellPack {
    pub fn validate(&self) -> Result<(), String> {
        if self.id.trim().is_empty() {
            return Err("shell pack: empty id".into());
        }
        if self.provider_id.trim().is_empty() {
            return Err(format!("shell pack `{}`: empty provider_id", self.id));
        }
        if self.menu_ids.is_empty() {
            return Err(format!("shell pack `{}`: empty menu_ids", self.id));
        }
        if self.route_prefixes.is_empty() {
            return Err(format!("shell pack `{}`: empty route_prefixes", self.id));
        }
        for prefix in &self.route_prefixes {
            if !prefix.starts_with("/admin/") || prefix.ends_with('/') || prefix.contains('{') {
                return Err(format!(
                    "shell pack `{}`: invalid route prefix `{prefix}`",
                    self.id
                ));
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Default)]
pub struct ShellPackContribution {
    pub packs: Vec<ShellPack>,
}

#[derive(Debug, Clone, Default)]
pub struct ApplicationSurfaceContribution {
    pub surfaces: Vec<(String, crate::ApplicationSurface)>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pack(id: &str, menus: &[&str], prefixes: &[&str]) -> ShellPack {
        ShellPack {
            id: id.into(),
            title: "T".into(),
            title_i18n: Default::default(),
            provider_id: "forge.module.system".into(),
            menu_ids: menus.iter().map(|s| (*s).to_string()).collect(),
            route_prefixes: prefixes.iter().map(|s| (*s).to_string()).collect(),
            sort: 0,
        }
    }

    #[test]
    fn empty_id_fails() {
        assert!(pack("", &["m"], &["/admin/x"]).validate().is_err());
    }

    #[test]
    fn empty_menu_ids_fails() {
        assert!(pack("p", &[], &["/admin/x"]).validate().is_err());
    }

    #[test]
    fn empty_prefixes_fails() {
        assert!(pack("p", &["m"], &[]).validate().is_err());
    }

    #[test]
    fn bare_prefix_fails() {
        assert!(pack("p", &["m"], &["/admin/"]).validate().is_err());
    }

    #[test]
    fn template_prefix_fails() {
        assert!(pack("p", &["m"], &["/admin/x/{id}"]).validate().is_err());
    }

    #[test]
    fn valid_pack_passes() {
        assert!(pack("p", &["m"], &["/admin/users"]).validate().is_ok());
    }
}
