//! Platform-only menu classification (design 2026-12-16 §8): deployment-level
//! surfaces never reach tenant roles.

use forge_module_system::platform_only_menus::{is_platform_only_menu, validate_tenant_menu_grants};

#[test]
fn deployment_surfaces_are_platform_only() {
    for id in [
        "dashboard",
        "system.tenants",
        "system.apps",
        "system.menus",
        "system.products",
        "monitor.sessions",
        "ops.jobs",
        "ops.messaging.inbox",
        "system.infra.ai.overview",
        "button:payment.refund",
        "button:ai.test",
        "button:integrations.access",
    ] {
        assert!(is_platform_only_menu(id), "{id}");
    }
}

#[test]
fn tenant_self_service_menus_are_grantable() {
    for id in [
        "system.users",
        "system.roles",
        "system.depts",
        "system.dicts",
        "settings.general",
        "profile",
        "button:system.user.create",
    ] {
        assert!(!is_platform_only_menu(id), "{id}");
    }
}

#[test]
fn tenant_grants_reject_platform_only_menus() {
    let ok = vec!["system.users".to_string(), "system.roles".to_string()];
    assert!(validate_tenant_menu_grants(&ok).is_ok());
    let bad = vec!["system.users".to_string(), "system.tenants".to_string()];
    let err = validate_tenant_menu_grants(&bad).unwrap_err();
    assert!(err.contains("platform_only_menu: system.tenants"), "{err}");
}
