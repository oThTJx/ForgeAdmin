//! Typed menu tree assembly + authorization (no hand-written field JSON).

use crate::catalog::MenuRecord;
use forge_kernel::core::permissions_grant;
use serde::Serialize;
use std::collections::{BTreeSet, HashMap, HashSet};

#[derive(Debug, Clone, Serialize)]
pub struct MenuTreeNode {
    #[serde(flatten)]
    pub menu: MenuRecord,
    /// Owning application (navigation grouping; resolved from owner ancestry).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub app_key: Option<String>,
    pub children: Vec<MenuTreeNode>,
}

/// Build a forest from a flat menu list (already filtered/authorized).
pub fn build_menu_tree(menus: &[MenuRecord]) -> Vec<MenuTreeNode> {
    fn children_of(menus: &[MenuRecord], parent: Option<&str>) -> Vec<MenuTreeNode> {
        let mut rows: Vec<&MenuRecord> = menus
            .iter()
            .filter(|m| m.parent_id.as_deref() == parent)
            .collect();
        rows.sort_by(|a, b| a.sort.cmp(&b.sort).then_with(|| a.id.cmp(&b.id)));
        rows.into_iter()
            .map(|m| MenuTreeNode {
                menu: m.clone(),
                app_key: None,
                children: children_of(menus, Some(m.id.as_str())),
            })
            .collect()
    }
    children_of(menus, None)
}

/// Authorize menus then assemble a typed tree.
///
/// Ancestor dirs are structural only (must exist, enabled, type=dir); they are
/// not re-checked against `menu_ids ∩ permission`.
pub fn authorized_menu_tree(
    permissions: &[String],
    granted_ids: &BTreeSet<String>,
    wildcard: bool,
    menus: Vec<MenuRecord>,
) -> Vec<MenuTreeNode> {
    let by_id: HashMap<String, MenuRecord> = menus.into_iter().map(|m| (m.id.clone(), m)).collect();
    let enabled: HashMap<&str, &MenuRecord> = by_id
        .iter()
        .filter(|(_, m)| m.enabled)
        .map(|(id, m)| (id.as_str(), m))
        .collect();

    let mut include: BTreeSet<String> = enabled
        .values()
        .filter(|m| m.menu_type != "button")
        .filter(|m| {
            let permission_ok = m
                .permission
                .as_deref()
                .map(|p| permissions_grant(permissions.iter().map(String::as_str), p))
                .unwrap_or(true);
            let menu_ok = wildcard || granted_ids.contains(&m.id);
            permission_ok && menu_ok
        })
        .map(|m| m.id.clone())
        .collect();

    // Pull structural ancestor dirs (no permission/menu_ids re-check).
    for id in include.clone() {
        let mut cursor = enabled.get(id.as_str()).copied();
        let mut seen = HashSet::new();
        while let Some(node) = cursor {
            if !seen.insert(node.id.as_str()) {
                break;
            }
            let Some(parent_id) = node.parent_id.as_deref() else {
                break;
            };
            let Some(parent) = enabled.get(parent_id).copied() else {
                break;
            };
            if parent.menu_type == "dir" {
                include.insert(parent.id.clone());
            }
            cursor = Some(parent);
        }
    }

    let mut flat = Vec::new();
    for id in &include {
        let Some(menu) = enabled.get(id.as_str()).copied() else {
            continue;
        };
        if ancestor_chain_ok(menu, &enabled) {
            flat.push((*menu).clone());
        }
    }
    build_menu_tree(&flat)
}

fn ancestor_chain_ok(menu: &MenuRecord, enabled: &HashMap<&str, &MenuRecord>) -> bool {
    let mut cursor = menu.parent_id.as_deref();
    let mut seen = HashSet::new();
    while let Some(parent_id) = cursor {
        if !seen.insert(parent_id) {
            return false;
        }
        let Some(parent) = enabled.get(parent_id).copied() else {
            return false;
        };
        if parent.menu_type != "dir" || !parent.enabled {
            return false;
        }
        cursor = parent.parent_id.as_deref();
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture_menu() -> MenuRecord {
        MenuRecord {
            id: "dashboard".into(),
            title: "Dashboard".into(),
            menu_type: "menu".into(),
            path: Some("/dashboard".into()),
            component_key: Some("dashboard".into()),
            description: Some("home".into()),
            enabled: true,
            ..MenuRecord::default()
        }
    }

    #[test]
    fn tree_serialization_contains_every_public_menu_field() {
        let node = MenuTreeNode {
            menu: fixture_menu(),
            app_key: None,
            children: Vec::new(),
        };
        let value = serde_json::to_value(node).unwrap();
        assert!(value.get("enabled").is_some());
        assert!(value.get("description").is_some());
        assert!(value.get("admin_edited").is_none());
        assert!(value.get("children").is_some());
    }
}
