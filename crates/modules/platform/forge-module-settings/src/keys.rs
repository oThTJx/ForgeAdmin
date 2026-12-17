//! Typed settings keys owned by this module.
//!
//! Product runtime switches stay in profile / environment / Cargo features,
//! never here. This module currently owns no typed key; the surface, audit and
//! ACL machinery remain shared infrastructure for owning Modules.

use forge_contracts::settings::SettingsKey;

pub fn settings_keys() -> Vec<SettingsKey> {
    Vec::new()
}
