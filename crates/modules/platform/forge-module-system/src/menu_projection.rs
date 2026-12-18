//! Project shell packs into the bound application's menu forest (ADR-030 §5).

use crate::app_shell_index::AppShellView;
use crate::catalog::MenuRecord;
use crate::menu_tree::MenuTreeNode;
use std::collections::{BTreeMap, BTreeSet};

/// Merge pack menus under synthetic `shell.embed.*` directories into `primary`.
///
/// Provider top-level dirs (e.g. `system`) are never copied — only the pack's
/// `menu_ids` (reparented) plus a synthetic dir per pack that contributed at
/// least one matching record from `all`.
pub fn project_shell_menus(
    mut primary: Vec<MenuRecord>,
    shell: Option<&AppShellView>,
    all: &[MenuRecord],
) -> Vec<MenuRecord> {
    let Some(shell) = shell else {
        return primary;
    };
    let by_id: BTreeMap<&str, &MenuRecord> = all.iter().map(|m| (m.id.as_str(), m)).collect();
    let mut seen: BTreeSet<String> = primary.iter().map(|m| m.id.clone()).collect();
    let mut reparented_ancestors: BTreeSet<String> = BTreeSet::new();

    for pack in &shell.packs {
        let mut matched = Vec::new();
        for menu_id in &pack.menu_ids {
            if let Some(row) = by_id.get(menu_id.as_str()) {
                matched.push((*row).clone());
            }
        }
        if matched.is_empty() {
            continue;
        }
        for row in &matched {
            let mut cursor = row.parent_id.as_deref();
            while let Some(parent_id) = cursor {
                let Some(parent) = by_id.get(parent_id) else {
                    break;
                };
                if parent.menu_type == "dir" {
                    reparented_ancestors.insert(parent.id.clone());
                }
                cursor = parent.parent_id.as_deref();
            }
        }
        let dir_id = format!("shell.embed.{}", pack.pack_id);
        if seen.insert(dir_id.clone()) {
            primary.push(MenuRecord {
                id: dir_id.clone(),
                parent_id: None,
                title: pack.title.clone(),
                title_i18n: pack.title_i18n.clone(),
                menu_type: "dir".into(),
                always_show: true,
                sort: pack.sort,
                owner_id: None,
                ..Default::default()
            });
        }
        for mut row in matched {
            row.parent_id = Some(dir_id.clone());
            if seen.insert(row.id.clone()) {
                primary.push(row);
            } else if let Some(existing) = primary.iter_mut().find(|m| m.id == row.id) {
                existing.parent_id = Some(dir_id.clone());
            }
        }
    }
    let parents_with_children: BTreeSet<String> =
        primary.iter().filter_map(|m| m.parent_id.clone()).collect();
    primary.retain(|menu| {
        !(menu.menu_type == "dir"
            && reparented_ancestors.contains(&menu.id)
            && !parents_with_children.contains(&menu.id))
    });
    primary
}

/// Drop empty `shell.embed.*` directories after RBAC tree assembly (spec §5).
pub fn drop_empty_synthetic_dirs(nodes: &mut Vec<MenuTreeNode>) {
    nodes.retain_mut(|node| {
        drop_empty_synthetic_dirs(&mut node.children);
        !(node.menu.id.starts_with("shell.embed.") && node.children.is_empty())
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app_shell_index::{AppShellView, ShellPackProjection};

    fn menu(id: &str, parent: Option<&str>, owner: &str) -> MenuRecord {
        MenuRecord {
            id: id.into(),
            parent_id: parent.map(str::to_string),
            title: id.into(),
            menu_type: "menu".into(),
            owner_id: Some(owner.into()),
            ..Default::default()
        }
    }

    fn view() -> AppShellView {
        AppShellView {
            app_key: "forge.app.mall".into(),
            packs: vec![ShellPackProjection {
                pack_id: "identity.staff".into(),
                title: "组织与权限".into(),
                title_i18n: Default::default(),
                sort: 10,
                menu_ids: vec!["system.users".into()],
                route_prefixes: vec!["/admin/users".into()],
                required: false,
            }],
            projected_menu_ids: vec!["system.users".into()],
            own_route_prefixes: vec![],
            hosted_route_prefixes: vec![],
            allowed_route_prefixes: vec![],
        }
    }

    #[test]
    fn reparents_under_synthetic_dir() {
        let all = vec![
            menu("system", None, "forge.module.system"),
            menu("system.users", Some("system"), "forge.module.system"),
            menu("biz.mall", None, "forge.module.mall"),
        ];
        let primary = vec![all[2].clone()];
        let out = project_shell_menus(primary, Some(&view()), &all);
        let users = out.iter().find(|m| m.id == "system.users").unwrap();
        assert_eq!(
            users.parent_id.as_deref(),
            Some("shell.embed.identity.staff")
        );
        let dir = out
            .iter()
            .find(|m| m.id == "shell.embed.identity.staff")
            .unwrap();
        assert_eq!(dir.parent_id, None);
        assert_eq!(dir.menu_type, "dir");
        assert!(dir.always_show);
        assert!(!out.iter().any(|m| m.id == "system"));
    }

    #[test]
    fn drops_synthetic_dir_when_no_projected_menus() {
        let all = vec![menu("biz.mall", None, "forge.module.mall")];
        let orphan = AppShellView {
            app_key: "forge.app.mall".into(),
            packs: vec![ShellPackProjection {
                pack_id: "identity.staff".into(),
                title: "组织与权限".into(),
                title_i18n: Default::default(),
                sort: 10,
                menu_ids: vec!["system.users".into()],
                route_prefixes: vec!["/admin/users".into()],
                required: false,
            }],
            projected_menu_ids: vec!["system.users".into()],
            own_route_prefixes: vec![],
            hosted_route_prefixes: vec![],
            allowed_route_prefixes: vec![],
        };
        let out = project_shell_menus(all.clone(), Some(&orphan), &all);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].id, "biz.mall");
        assert!(!out.iter().any(|m| m.id.starts_with("shell.embed.")));
    }

    #[test]
    fn empty_shell_returns_primary() {
        let all = vec![menu("biz.mall", None, "forge.module.mall")];
        let out = project_shell_menus(all.clone(), None, &all);
        assert_eq!(out.len(), 1);
    }

    #[test]
    fn drop_empty_synthetic_dirs_removes_leaf_embeds() {
        let mut tree = vec![MenuTreeNode {
            menu: MenuRecord {
                id: "shell.embed.identity.staff".into(),
                menu_type: "dir".into(),
                ..Default::default()
            },
            app_key: None,
            children: vec![],
        }];
        drop_empty_synthetic_dirs(&mut tree);
        assert!(tree.is_empty());
    }
}
