//! Menu HTTP route catalog contract (no `/admin/menus/all`).

use forge_module_system::protected_route_catalog;
use http::Method;

#[test]
fn menu_routes_are_registered_without_all_alias() {
    let catalog = protected_route_catalog();
    let keys: Vec<String> = catalog.routes().keys().cloned().collect();

    assert!(keys.iter().any(|k| k == "GET /admin/menus"));
    assert!(keys.iter().any(|k| k == "POST /admin/menus"));
    assert!(keys.iter().any(|k| k == "PUT /admin/menus/{id}"));
    assert!(keys.iter().any(|k| k == "DELETE /admin/menus/{id}"));
    assert!(keys.iter().any(|k| k == "PUT /admin/menus/reorder"));
    assert!(keys.iter().any(|k| k == "GET /admin/menus/tree"));
    assert!(!keys.iter().any(|k| k.contains("/admin/menus/all")));
    assert_eq!(
        catalog.routes().get("PUT /admin/menus/reorder"),
        Some(&Method::PUT)
    );
    assert_eq!(
        catalog.routes().get("GET /admin/menus"),
        Some(&Method::GET)
    );
}
