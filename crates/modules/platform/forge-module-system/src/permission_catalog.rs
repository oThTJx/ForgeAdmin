//! Permission catalog (W7-1).
//!
//! Permission codes are the source of truth for authorization; menus only
//! *reference* catalog codes, so renaming or moving a menu can never change what
//! an API guard allows. The effective set is always
//! `role codes ∩ ceiling patterns` — an intersection, never an amplification.

use crate::catalog::MenuRecord;
use crate::role_model::DataScope;
use std::collections::BTreeSet;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Permission {
    pub code: String,
    pub data_scope: DataScope,
}

impl Permission {
    /// `resource.action[.subaction]`, lower-case segments only.
    pub fn new(code: impl Into<String>, data_scope: DataScope) -> Option<Self> {
        let code = code.into();
        let segments: Vec<&str> = code.split('.').collect();
        let valid = segments.len() >= 3
            && segments.iter().all(|segment| {
                !segment.is_empty()
                    && segment.chars().all(|c| {
                        c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_'
                    })
            });
        valid.then_some(Self { code, data_scope })
    }
}

pub trait PermissionCatalog {
    fn all(&self) -> Vec<Permission>;

    fn has(&self, code: &str) -> bool {
        self.all().iter().any(|permission| permission.code == code)
    }
}

#[derive(Debug, Clone, Default)]
pub struct StaticPermissionCatalog {
    permissions: Vec<Permission>,
}

impl StaticPermissionCatalog {
    pub fn new(permissions: Vec<Permission>) -> Self {
        let mut seen = BTreeSet::new();
        Self {
            permissions: permissions
                .into_iter()
                .filter(|permission| seen.insert(permission.code.clone()))
                .collect(),
        }
    }
}

impl PermissionCatalog for StaticPermissionCatalog {
    fn all(&self) -> Vec<Permission> {
        self.permissions.clone()
    }
}

/// `effective = role codes ∩ expand(ceiling)`.
///
/// A wildcard ceiling can only keep codes the role already holds; it can never
/// add one.
pub fn effective_permissions(role_codes: &[String], ceiling: &[String]) -> BTreeSet<String> {
    let patterns: Vec<&str> = ceiling.iter().map(String::as_str).collect();
    role_codes
        .iter()
        .filter(|code| forge_kernel::core::permissions_grant(patterns.iter().copied(), code))
        .cloned()
        .collect()
}

/// Catalog codes referenced by a role's menu set.
///
/// Derived from `MenuRecord.permission` (never from menu ids or names), so a
/// renamed or moved menu keeps granting the same code.
pub fn permission_codes_for_menus(
    menu_ids: &[String],
    menus: &[MenuRecord],
) -> Vec<String> {
    let mut codes: Vec<String> = menus
        .iter()
        .filter(|menu| menu_ids.iter().any(|id| id == &menu.id))
        .filter(|menu| menu.menu_type != "dir")
        .filter_map(|menu| menu.permission.clone())
        .collect();
    codes.sort();
    codes.dedup();
    codes
}
