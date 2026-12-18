//! Admin route ownership + default-deny surface (ADR-030 §4).

use forge_admin_runtime::AdminRouteScope;
use forge_web_axum::RouteCatalog;

/// Paths exempt from application-shell allowlists (session/picker/meta).
/// `/admin/app-catalog` is NOT global: host-scoped (exposes compiled/profile facts).
pub const GLOBAL_ADMIN_PREFIXES: &[&str] = &[
    "/auth",
    "/admin/products",
    "/admin/session",
    "/admin/menus",
    "/admin/meta",
    "/admin/saved-views",
    "/admin/access",
    // Platform-admin-only support surface (ADR-040): it targets a tenant but is
    // never mounted inside a tenant's application shell.
    "/admin/impersonation",
    "/admin/approvals",
    // SCIM provisioning is a platform-admin surface (ADR-039): bearer-token
    // driven, never part of a tenant application shell.
    "/admin/scim",
    "/openapi",
    "/health",
    "/realtime",
];

pub fn is_global_admin_path(path: &str) -> bool {
    GLOBAL_ADMIN_PREFIXES
        .iter()
        .any(|prefix| path == *prefix || path.starts_with(&format!("{prefix}/")))
}

/// Every protected `/admin/*` route (except GLOBAL) must be covered by a declared scope.
pub fn validate_admin_route_coverage(
    catalog: &RouteCatalog,
    scopes: &[AdminRouteScope],
) -> Result<(), String> {
    for scope in scopes {
        scope.validate()?;
    }
    let prefixes: Vec<&str> = scopes
        .iter()
        .flat_map(|scope| scope.prefixes.iter().map(String::as_str))
        .collect();
    let mut uncovered: Vec<&str> = catalog
        .routes()
        .keys()
        .filter_map(|key| key.split_once(' ').map(|(_method, path)| path))
        .filter(|path| path.starts_with("/admin/") && !is_global_admin_path(path))
        .filter(|path| {
            !prefixes
                .iter()
                .any(|prefix| path == prefix || path.starts_with(&format!("{prefix}/")))
        })
        .collect();
    if !uncovered.is_empty() {
        uncovered.sort_unstable();
        uncovered.dedup();
        return Err(format!(
            "admin routes without owner scope: {}",
            uncovered.join(", ")
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use http::Method;

    fn catalog() -> RouteCatalog {
        RouteCatalog::new()
            .route(Method::GET, "/admin/mall/products")
            .route(Method::GET, "/admin/users")
    }

    #[test]
    fn missing_owner_fails() {
        let err = validate_admin_route_coverage(&catalog(), &[]).unwrap_err();
        assert!(err.contains("/admin/mall/products"), "{err}");
    }

    #[test]
    fn global_paths_are_exempt() {
        let scopes = vec![AdminRouteScope {
            owner_id: "forge.module.mall".into(),
            prefixes: vec!["/admin/mall".into(), "/admin/users".into()],
        }];
        assert!(validate_admin_route_coverage(&catalog(), &scopes).is_ok());
    }

    #[test]
    fn saved_views_is_global_for_every_shell() {
        assert!(is_global_admin_path("/admin/saved-views"));
        assert!(is_global_admin_path("/admin/saved-views/view-1"));
    }

    #[test]
    fn app_catalog_is_scoped_not_global() {
        assert!(!is_global_admin_path("/admin/app-catalog"));
        let catalog = catalog().route(Method::GET, "/admin/app-catalog");
        let mall_only = vec![AdminRouteScope {
            owner_id: "forge.module.mall".into(),
            prefixes: vec!["/admin/mall".into(), "/admin/users".into()],
        }];
        assert!(validate_admin_route_coverage(&catalog, &mall_only).is_err());
        let with_host = vec![
            AdminRouteScope {
                owner_id: "forge.module.mall".into(),
                prefixes: vec!["/admin/mall".into(), "/admin/users".into()],
            },
            AdminRouteScope {
                owner_id: "forge.host.admin".into(),
                prefixes: vec!["/admin/app-catalog".into()],
            },
        ];
        assert!(validate_admin_route_coverage(&catalog, &with_host).is_ok());
    }
}
