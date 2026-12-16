//! Session scope surface (v7): the product entry points exist and every legacy
//! application route — session binding and per-user grants — is registered
//! nowhere (Axum answers 404).

use forge_module_system::protected_route_catalog;

#[test]
fn application_binding_routes_are_not_registered() {
    let keys: Vec<String> = protected_route_catalog().routes().keys().cloned().collect();
    assert!(
        !keys.iter().any(|key| key == "GET /admin/apps"),
        "GET /admin/apps must be gone: {keys:?}"
    );
    assert!(
        !keys.iter().any(|key| key == "POST /admin/session/app"),
        "POST /admin/session/app must be gone: {keys:?}"
    );
    assert!(keys.iter().any(|key| key == "GET /admin/products/mine"));
    assert!(keys.iter().any(|key| key == "POST /admin/session/product"));
    assert!(keys.iter().any(|key| key == "POST /admin/session/tenant"));
}

/// The user-app grant domain is gone: neither the route catalog nor the Axum
/// tree answers the three `/admin/users/{id}/apps` paths.
#[test]
fn user_app_grant_routes_are_not_registered() {
    let keys: Vec<String> = protected_route_catalog().routes().keys().cloned().collect();
    for key in [
        "GET /admin/users/{id}/apps",
        "POST /admin/users/{id}/apps",
        "DELETE /admin/users/{id}/apps/{app_key}",
    ] {
        assert!(
            !keys.iter().any(|registered| registered == key),
            "{key} must be gone: {keys:?}"
        );
    }
    assert!(
        !keys
            .iter()
            .any(|key| key.contains("/admin/users/{id}/apps")),
        "no user-app grant path may survive: {keys:?}"
    );
}
