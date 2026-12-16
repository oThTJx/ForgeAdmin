//! Menu grantability by identity domain (design 2026-12-16 §8).
//!
//! The platform application carries deployment-level surfaces (tenants,
//! applications, monitoring, ops, AI/payment/integration consoles). Those menus
//! must never be granted to a tenant role: the tenant-admin product ships its
//! own explicit menu set (users/roles/depts/settings), and the product-level
//! menu ceiling is not a security boundary on its own.

/// Menus that only the platform domain may grant.
pub fn is_platform_only_menu(id: &str) -> bool {
    matches!(
        id,
        "dashboard"
            | "system.tenants"
            | "system.apps"
            | "system.menus"
            | "system.products"
            | "capabilities"
    ) || id.starts_with("monitor.")
        || id.starts_with("ops.")
        || id.starts_with("system.infra")
        || id.starts_with("button:payment.")
        || id.starts_with("button:ai.")
        || id.starts_with("button:integrations.")
        || id.starts_with("button:system.apikey")
        || id.starts_with("button:admin.saved_views")
}

/// Reject a tenant-role grant list that contains platform-only menus.
pub fn validate_tenant_menu_grants(menu_ids: &[String]) -> Result<(), String> {
    if let Some(id) = menu_ids.iter().find(|id| is_platform_only_menu(id)) {
        return Err(format!("platform_only_menu: {id}"));
    }
    Ok(())
}
