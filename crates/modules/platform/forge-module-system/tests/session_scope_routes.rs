//! Session scope surface (v7): the product entry points exist and the legacy
//! application-binding routes are registered nowhere (Axum answers 404).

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
