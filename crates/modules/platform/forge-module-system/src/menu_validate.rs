//! Menu field validation with stable error codes.

use crate::app_catalog::{resolve_menu_app_key, resolve_menu_owner_id, AppCatalog, APP_KEY_PREFIX};
use crate::catalog::MenuRecord;
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MenuValidationError {
    code: &'static str,
}

impl MenuValidationError {
    pub fn new(code: &'static str) -> Self {
        Self { code }
    }

    pub fn code(&self) -> &'static str {
        self.code
    }
}

impl std::fmt::Display for MenuValidationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.code)
    }
}

impl std::error::Error for MenuValidationError {}

pub fn canonicalize_menu_path(path: &str) -> Result<String, MenuValidationError> {
    if path == "/" || path.is_empty() {
        return Err(MenuValidationError::new("menu.path.invalid"));
    }
    if !path.starts_with('/') || path.starts_with("//") {
        return Err(MenuValidationError::new("menu.path.invalid"));
    }
    if path.ends_with('/') {
        return Err(MenuValidationError::new("menu.path.invalid"));
    }
    if path
        .chars()
        .any(|c| c.is_whitespace() || matches!(c, '\\' | '?' | '#' | ':'))
    {
        return Err(MenuValidationError::new("menu.path.invalid"));
    }
    if path.len() > 128 {
        return Err(MenuValidationError::new("menu.path.too_long"));
    }
    Ok(path.to_string())
}

fn is_http_url(raw: &str) -> bool {
    if raw.chars().any(char::is_whitespace) {
        return false;
    }
    let (scheme, rest) = if let Some(rest) = raw.strip_prefix("https://") {
        ("https", rest)
    } else if let Some(rest) = raw.strip_prefix("http://") {
        ("http", rest)
    } else {
        return false;
    };
    let _ = scheme;
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    if host.is_empty() {
        return false;
    }
    host.contains('.') || host == "localhost" || host.parse::<std::net::Ipv4Addr>().is_ok()
}

fn query_key_ok(key: &str) -> bool {
    let mut chars = key.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !(first.is_ascii_alphabetic() || first == '_') {
        return false;
    }
    chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
}

fn is_routable_page(menu: &MenuRecord) -> bool {
    if !menu.enabled {
        return false;
    }
    match menu.menu_type.as_str() {
        "menu" => menu.path.is_some() && menu.component_key.is_some(),
        "link" => menu.iframe && menu.path.is_some() && menu.link_url.is_some(),
        _ => false,
    }
}

pub fn validate_menu(menu: &MenuRecord, all: &[MenuRecord]) -> Result<(), MenuValidationError> {
    if !matches!(menu.menu_type.as_str(), "dir" | "menu" | "button" | "link") {
        return Err(MenuValidationError::new("menu.type.invalid"));
    }
    if menu.title.trim().is_empty() {
        return Err(MenuValidationError::new("menu.title.required"));
    }
    if menu.title.chars().count() > 64 {
        return Err(MenuValidationError::new("menu.title.too_long"));
    }
    if menu.sort < 0 {
        return Err(MenuValidationError::new("menu.sort.invalid"));
    }
    if menu
        .badge_text
        .as_ref()
        .is_some_and(|t| t.chars().count() > 16)
        || menu
            .description
            .as_ref()
            .is_some_and(|t| t.chars().count() > 200)
    {
        return Err(MenuValidationError::new("menu.text.too_long"));
    }
    if menu.fixed_tab && menu.hide_tab {
        return Err(MenuValidationError::new("menu.tab.conflict"));
    }
    if menu.query_params.len() > 16 {
        return Err(MenuValidationError::new("menu.query.invalid"));
    }
    for (key, value) in &menu.query_params {
        if !query_key_ok(key) || value.chars().count() > 256 {
            return Err(MenuValidationError::new("menu.query.invalid"));
        }
    }

    let path = match &menu.path {
        Some(raw) => Some(canonicalize_menu_path(raw)?),
        None => None,
    };
    if let Some(path) = path.as_deref() {
        let dup = all.iter().any(|other| {
            other.id != menu.id
                && other.enabled
                && other
                    .path
                    .as_deref()
                    .and_then(|p| canonicalize_menu_path(p).ok())
                    .as_deref()
                    == Some(path)
        });
        if dup {
            return Err(MenuValidationError::new("menu.path.duplicate"));
        }
    }

    if let Some(parent_id) = &menu.parent_id {
        let Some(parent) = all.iter().find(|m| &m.id == parent_id) else {
            return Err(MenuValidationError::new("menu.parent.not_found"));
        };
        if parent.id == menu.id {
            return Err(MenuValidationError::new("menu.parent.cycle"));
        }
        // Detect "move under descendant" before requiring parent to be a dir,
        // so a menu/link descendant still yields menu.parent.cycle.
        if !menu.id.is_empty() {
            let mut cursor = Some(parent);
            let mut seen = HashSet::new();
            while let Some(node) = cursor {
                if !seen.insert(node.id.clone()) {
                    break;
                }
                if node.id == menu.id {
                    return Err(MenuValidationError::new("menu.parent.cycle"));
                }
                cursor = node
                    .parent_id
                    .as_ref()
                    .and_then(|pid| all.iter().find(|m| &m.id == pid));
            }
        }
        let allowed_parent = match menu.menu_type.as_str() {
            "button" => matches!(parent.menu_type.as_str(), "dir" | "menu"),
            _ => parent.menu_type == "dir",
        };
        if !allowed_parent {
            let code = if menu.menu_type == "button" {
                "menu.button.parent_invalid"
            } else {
                "menu.parent.not_directory"
            };
            return Err(MenuValidationError::new(code));
        }
    }

    match menu.menu_type.as_str() {
        "dir" => {
            if menu.permission.is_some() {
                return Err(MenuValidationError::new("menu.dir.permission_forbidden"));
            }
            if menu.path.is_some()
                || menu.component_key.is_some()
                || menu.redirect.is_some()
                || menu.link_url.is_some()
                || menu.iframe
                || menu.active_path.is_some()
                || !menu.query_params.is_empty()
                || menu.fixed_tab
                || menu.hide_tab
                || !menu.keep_alive
            {
                return Err(MenuValidationError::new("menu.dir.invalid_field"));
            }
        }
        "menu" => {
            if path.is_none() {
                return Err(MenuValidationError::new("menu.menu.required_path"));
            }
            if menu.component_key.is_none() && menu.redirect.is_none() {
                return Err(MenuValidationError::new("menu.menu.target_required"));
            }
            if menu.link_url.is_some() || menu.iframe {
                return Err(MenuValidationError::new("menu.menu.invalid_field"));
            }
            if !menu.always_show {
                // always_show only applies to dir; reject explicit false on menu
                return Err(MenuValidationError::new("menu.menu.invalid_field"));
            }
        }
        "link" => {
            let Some(url) = menu.link_url.as_deref() else {
                return Err(MenuValidationError::new("menu.link.invalid_url"));
            };
            if !is_http_url(url) {
                return Err(MenuValidationError::new("menu.link.invalid_url"));
            }
            if menu.component_key.is_some() || menu.redirect.is_some() {
                return Err(MenuValidationError::new("menu.link.invalid_field"));
            }
            if menu.iframe {
                if path.is_none() {
                    return Err(MenuValidationError::new("menu.link.path_required"));
                }
            } else if path.is_some() {
                return Err(MenuValidationError::new("menu.link.invalid_field"));
            }
            if !menu.iframe
                && (!menu.keep_alive
                    || menu.fixed_tab
                    || menu.hide_tab
                    || menu.active_path.is_some())
            {
                return Err(MenuValidationError::new("menu.link.invalid_field"));
            }
            if !menu.always_show {
                return Err(MenuValidationError::new("menu.link.invalid_field"));
            }
        }
        "button" => {
            if menu.parent_id.is_none() {
                return Err(MenuValidationError::new("menu.button.parent_required"));
            }
            if menu
                .permission
                .as_deref()
                .map(str::trim)
                .unwrap_or("")
                .is_empty()
            {
                return Err(MenuValidationError::new("menu.button.permission_required"));
            }
            if menu.path.is_some()
                || menu.component_key.is_some()
                || menu.redirect.is_some()
                || menu.link_url.is_some()
                || menu.active_path.is_some()
                || menu.iframe
                || !menu.query_params.is_empty()
                || menu.fixed_tab
                || menu.hide_tab
                || menu.badge_dot
                || menu.badge_text.is_some()
            {
                return Err(MenuValidationError::new("menu.button.route_forbidden"));
            }
        }
        _ => {}
    }

    let children: Vec<&MenuRecord> = all
        .iter()
        .filter(|c| c.parent_id.as_deref() == Some(menu.id.as_str()))
        .collect();
    match menu.menu_type.as_str() {
        "link" if !children.is_empty() => {
            return Err(MenuValidationError::new("menu.type.has_children"));
        }
        "menu" if children.iter().any(|c| c.menu_type != "button") => {
            return Err(MenuValidationError::new("menu.type.has_children"));
        }
        "button" if !children.is_empty() => {
            return Err(MenuValidationError::new("menu.type.has_children"));
        }
        _ => {}
    }

    if let Some(redirect) = &menu.redirect {
        if menu.menu_type != "menu" {
            return Err(MenuValidationError::new("menu.menu.invalid_field"));
        }
        let canonical = canonicalize_menu_path(redirect)
            .map_err(|_| MenuValidationError::new("menu.redirect.invalid_target"))?;
        if path.as_deref() == Some(canonical.as_str()) {
            return Err(MenuValidationError::new("menu.redirect.cycle"));
        }
        let target_ok = all.iter().any(|other| {
            other.id != menu.id
                && is_routable_page(other)
                && other
                    .path
                    .as_deref()
                    .and_then(|p| canonicalize_menu_path(p).ok())
                    .as_deref()
                    == Some(canonical.as_str())
        });
        if !target_ok {
            return Err(MenuValidationError::new("menu.redirect.invalid_target"));
        }
    }

    if let Some(active) = &menu.active_path {
        if !matches!(
            (menu.menu_type.as_str(), menu.iframe),
            ("menu", _) | ("link", true)
        ) {
            return Err(MenuValidationError::new("menu.active_path.invalid_target"));
        }
        let canonical = canonicalize_menu_path(active)
            .map_err(|_| MenuValidationError::new("menu.active_path.invalid_target"))?;
        let exists = all.iter().any(|other| {
            other.enabled
                && other
                    .path
                    .as_deref()
                    .and_then(|p| canonicalize_menu_path(p).ok())
                    .as_deref()
                    == Some(canonical.as_str())
        });
        if !exists {
            return Err(MenuValidationError::new("menu.active_path.invalid_target"));
        }
    }

    Ok(())
}

/// Reject cross-application parent links and retired `forge.app.*` parents.
///
/// Top-level menus (`parent_id = None`) skip this check. When a parent is set,
/// both the saved row and its parent must resolve to the same application via
/// [`resolve_menu_app_key`] (owner or ancestor fallback).
pub fn validate_menu_app_domain(
    menu: &MenuRecord,
    all: &[MenuRecord],
    catalog: &AppCatalog,
) -> Result<(), MenuValidationError> {
    let Some(parent_id) = menu.parent_id.as_deref() else {
        return Ok(());
    };
    if parent_id.starts_with(APP_KEY_PREFIX) {
        return Err(MenuValidationError::new("menu.parent.app_key_retired"));
    }
    let mut by_id: HashMap<String, MenuRecord> = all
        .iter()
        .map(|row| (row.id.clone(), row.clone()))
        .collect();
    by_id.insert(menu.id.clone(), menu.clone());
    let Some(parent) = by_id.get(parent_id).cloned() else {
        return Err(MenuValidationError::new("menu.parent.not_found"));
    };
    let parent_owner = resolve_menu_owner_id(
        parent.id.as_str(),
        parent.owner_id.as_deref(),
        parent.parent_id.as_deref(),
        &by_id,
    );
    let child_owner = resolve_menu_owner_id(
        menu.id.as_str(),
        menu.owner_id.as_deref(),
        menu.parent_id.as_deref(),
        &by_id,
    );
    let parent_key = resolve_menu_app_key(
        parent.id.as_str(),
        parent.owner_id.as_deref(),
        parent.parent_id.as_deref(),
        &by_id,
        catalog,
    );
    let child_key = resolve_menu_app_key(
        menu.id.as_str(),
        menu.owner_id.as_deref(),
        menu.parent_id.as_deref(),
        &by_id,
        catalog,
    );
    let agrees = match (child_key.as_deref(), parent_key.as_deref()) {
        (Some(child), Some(parent)) => child == parent,
        (None, Some(parent_app)) => child_owner.as_deref().is_some_and(|owner| {
            catalog
                .hosted_host_apps(owner)
                .iter()
                .any(|app| app == parent_app)
        }),
        (Some(child_app), None) => parent_owner.as_deref().is_some_and(|owner| {
            catalog
                .hosted_host_apps(owner)
                .iter()
                .any(|app| app == child_app)
        }),
        (None, None) => match (child_owner.as_deref(), parent_owner.as_deref()) {
            (Some(child), Some(parent))
                if catalog.is_hosted_owner(child) && catalog.is_hosted_owner(parent) =>
            {
                child == parent
                    || catalog
                        .hosted_host_apps(child)
                        .iter()
                        .any(|app| catalog.hosted_host_apps(parent).contains(app))
            }
            _ => false,
        },
    };
    if !agrees {
        return Err(MenuValidationError::new("menu.app.domain"));
    }
    Ok(())
}

pub fn validate_menu_delete(
    menu: &MenuRecord,
    all: &[MenuRecord],
) -> Result<(), MenuValidationError> {
    if menu.owner_id.is_some() {
        return Err(MenuValidationError::new("menu.delete.owned"));
    }
    if all
        .iter()
        .any(|child| child.parent_id.as_deref() == Some(menu.id.as_str()))
    {
        return Err(MenuValidationError::new("menu.delete.has_children"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn menu(id: &str, kind: &str) -> MenuRecord {
        MenuRecord {
            id: id.into(),
            title: format!("menu {id}"),
            menu_type: kind.into(),
            ..MenuRecord::default()
        }
    }

    #[test]
    fn rejects_non_canonical_paths() {
        for path in [
            "system", "/system/", "//system", "/sys tem", "/sys?x=1", "/sys:id", "/",
        ] {
            assert_eq!(
                canonicalize_menu_path(path).unwrap_err().code(),
                "menu.path.invalid"
            );
        }
        assert_eq!(canonicalize_menu_path("/system").unwrap(), "/system");
    }

    #[test]
    fn rejects_invalid_field_scope() {
        let mut dir = menu("d", "dir");
        dir.path = Some("/d".into());
        assert_eq!(
            validate_menu(&dir, &[dir.clone()]).unwrap_err().code(),
            "menu.dir.invalid_field"
        );

        let mut dir_iframe = menu("d2", "dir");
        dir_iframe.iframe = true;
        assert_eq!(
            validate_menu(&dir_iframe, &[dir_iframe.clone()])
                .unwrap_err()
                .code(),
            "menu.dir.invalid_field"
        );

        let mut dir_keep = menu("d3", "dir");
        dir_keep.keep_alive = false;
        assert_eq!(
            validate_menu(&dir_keep, &[dir_keep.clone()])
                .unwrap_err()
                .code(),
            "menu.dir.invalid_field"
        );

        let mut m = menu("m", "menu");
        m.path = Some("/m".into());
        m.component_key = Some("m".into());
        m.link_url = Some("https://example.com".into());
        assert_eq!(
            validate_menu(&m, &[m.clone()]).unwrap_err().code(),
            "menu.menu.invalid_field"
        );

        let mut link = menu("l", "link");
        link.link_url = Some("https://example.com".into());
        link.path = Some("/outer".into());
        assert_eq!(
            validate_menu(&link, &[link.clone()]).unwrap_err().code(),
            "menu.link.invalid_field"
        );

        let mut external_link = menu("le", "link");
        external_link.link_url = Some("https://example.com".into());
        external_link.keep_alive = false;
        assert_eq!(
            validate_menu(&external_link, &[external_link.clone()])
                .unwrap_err()
                .code(),
            "menu.link.invalid_field"
        );

        let mut tabs = menu("t", "menu");
        tabs.path = Some("/t".into());
        tabs.component_key = Some("t".into());
        tabs.fixed_tab = true;
        tabs.hide_tab = true;
        assert_eq!(
            validate_menu(&tabs, &[tabs.clone()]).unwrap_err().code(),
            "menu.tab.conflict"
        );

        let mut always = menu("a", "menu");
        always.path = Some("/a".into());
        always.component_key = Some("a".into());
        always.always_show = false;
        assert_eq!(
            validate_menu(&always, &[always.clone()])
                .unwrap_err()
                .code(),
            "menu.menu.invalid_field"
        );
    }

    #[test]
    fn redirect_requires_enabled_routable_target() {
        let target = MenuRecord {
            path: Some("/t".into()),
            component_key: Some("t".into()),
            ..menu("t", "menu")
        };
        let mut alias = MenuRecord {
            path: Some("/a".into()),
            redirect: Some("/t".into()),
            ..menu("a", "menu")
        };
        assert!(validate_menu(&alias, &[target.clone(), alias.clone()]).is_ok());

        alias.redirect = Some("/missing".into());
        assert_eq!(
            validate_menu(&alias, &[target.clone(), alias.clone()])
                .unwrap_err()
                .code(),
            "menu.redirect.invalid_target"
        );

        let disabled = MenuRecord {
            enabled: false,
            ..target.clone()
        };
        alias.redirect = Some("/t".into());
        assert_eq!(
            validate_menu(&alias, &[disabled, alias.clone()])
                .unwrap_err()
                .code(),
            "menu.redirect.invalid_target"
        );

        let redirect_only = MenuRecord {
            path: Some("/r".into()),
            redirect: Some("/t".into()),
            component_key: None,
            ..menu("r", "menu")
        };
        // target must be routable page, not redirect-only
        let page = MenuRecord {
            path: Some("/t".into()),
            component_key: Some("t".into()),
            ..menu("t", "menu")
        };
        assert!(validate_menu(&redirect_only, &[page.clone(), redirect_only.clone()]).is_ok());
        alias.redirect = Some("/r".into());
        assert_eq!(
            validate_menu(&alias, &[redirect_only, alias.clone()])
                .unwrap_err()
                .code(),
            "menu.redirect.invalid_target"
        );
    }

    #[test]
    fn ancestor_cycle_is_rejected() {
        let mut dir = menu("d", "dir");
        let mut child = MenuRecord {
            parent_id: Some("d".into()),
            path: Some("/c".into()),
            component_key: Some("c".into()),
            ..menu("c", "menu")
        };
        assert!(validate_menu(&child, &[dir.clone(), child.clone()]).is_ok());

        child.parent_id = Some("c".into());
        assert_eq!(
            validate_menu(&child, &[dir.clone(), child.clone()])
                .unwrap_err()
                .code(),
            "menu.parent.cycle"
        );

        child.parent_id = Some("d".into());
        dir.parent_id = Some("c".into());
        assert_eq!(
            validate_menu(&dir, &[child.clone(), dir.clone()])
                .unwrap_err()
                .code(),
            "menu.parent.cycle"
        );
    }

    fn domain_catalog() -> AppCatalog {
        use forge_admin_runtime::i18n_map;
        use forge_kernel::module::{ModuleDescriptor, ModuleKind};
        let surfaces = vec![
            (
                "forge.module.system".into(),
                forge_admin_runtime::ApplicationSurface {
                    title: "Platform".into(),
                    title_i18n: i18n_map("Platform", "Platform"),
                    icon: None,
                    sort: 900,
                    home_path: "/dashboard".into(),
                    includes: forge_admin_runtime::ShellIncludes::default(),
                },
            ),
            (
                "forge.module.mall".into(),
                forge_admin_runtime::ApplicationSurface {
                    title: "Mall".into(),
                    title_i18n: i18n_map("Mall", "Mall"),
                    icon: None,
                    sort: 10,
                    home_path: "/biz/mall".into(),
                    includes: forge_admin_runtime::ShellIncludes::default(),
                },
            ),
        ];
        AppCatalog::build(
            &[
                ModuleDescriptor::new("forge.module.system").module_kind(ModuleKind::Platform),
                ModuleDescriptor::new("forge.module.mall").module_kind(ModuleKind::App),
            ],
            &surfaces,
        )
        .expect("catalog")
    }

    #[test]
    fn rejects_retired_app_key_parent() {
        let catalog = domain_catalog();
        let orphan = MenuRecord {
            id: "forge.app.mall".into(),
            title: "Mall root".into(),
            menu_type: "dir".into(),
            ..MenuRecord::default()
        };
        let child = MenuRecord {
            parent_id: Some("forge.app.mall".into()),
            path: Some("/x".into()),
            component_key: Some("x".into()),
            ..menu("admin-x", "menu")
        };
        assert_eq!(
            validate_menu_app_domain(&child, &[orphan, child.clone()], &catalog)
                .unwrap_err()
                .code(),
            "menu.parent.app_key_retired"
        );
    }

    #[test]
    fn rejects_cross_application_parent() {
        let catalog = domain_catalog();
        let platform_dir = MenuRecord {
            owner_id: Some("forge.module.system".into()),
            ..menu("sys-dir", "dir")
        };
        let mall_menu = MenuRecord {
            parent_id: Some("sys-dir".into()),
            owner_id: Some("forge.module.mall".into()),
            path: Some("/mall".into()),
            component_key: Some("mall".into()),
            ..menu("mall-item", "menu")
        };
        assert_eq!(
            validate_menu_app_domain(&mall_menu, &[platform_dir, mall_menu.clone()], &catalog)
                .unwrap_err()
                .code(),
            "menu.app.domain"
        );
    }

    #[test]
    fn accepts_same_application_parent() {
        let catalog = domain_catalog();
        let mall_dir = MenuRecord {
            owner_id: Some("forge.module.mall".into()),
            ..menu("mall-dir", "dir")
        };
        let child = MenuRecord {
            parent_id: Some("mall-dir".into()),
            owner_id: None,
            path: Some("/mall/x".into()),
            component_key: Some("mall.x".into()),
            ..menu("admin-mall-x", "menu")
        };
        validate_menu_app_domain(&child, &[mall_dir, child.clone()], &catalog).unwrap();
    }

    #[test]
    fn delete_constraints() {
        let owned = MenuRecord {
            owner_id: Some("forge.module.system".into()),
            ..menu("o", "menu")
        };
        assert_eq!(
            validate_menu_delete(&owned, std::slice::from_ref(&owned))
                .unwrap_err()
                .code(),
            "menu.delete.owned"
        );
        let parent = menu("p", "dir");
        let child = MenuRecord {
            parent_id: Some("p".into()),
            path: Some("/c".into()),
            component_key: Some("c".into()),
            ..menu("c", "menu")
        };
        assert_eq!(
            validate_menu_delete(&parent, &[parent.clone(), child])
                .unwrap_err()
                .code(),
            "menu.delete.has_children"
        );
    }
}
